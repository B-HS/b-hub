//! Takes files from browsers, which send them from every site without cookies. A token from the hub proves that they may.
//!
//! The addresses, forms and answers are those of the server that did this before.

#[cfg(test)]
mod tests;

use std::{
    convert::Infallible,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll, ready},
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    body::{Body, BodyDataStream, Bytes, HttpBody},
    extract::{
        DefaultBodyLimit, FromRequest, Multipart, Request, State,
        multipart::{Field, MultipartError},
    },
    http::{StatusCode, header::CONTENT_LENGTH, request::Parts},
    response::{IntoResponse, Response},
    routing::post,
};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use sqlx::MySqlPool;
use tokio::{
    runtime::Handle,
    sync::Semaphore,
    time::{Instant, timeout, timeout_at},
};
use uuid::Uuid;

use super::blog::images::{self, NewImage};
use crate::{
    AppState, UploadServer,
    background::Background,
    blog::{UploadTokens, image_key},
    domain::Domain,
    drive::{Drive, Tiers},
    error::{AppError, ErrorReport},
    extract::ForwardedFor,
    heavy::{self, Busy, Lane},
    image_type,
    middleware::Unrecorded,
    picture::{self, Webp},
    rate_limit::client_key,
    spool::{Place, Queue, Spool, SpooledFile},
    storage::Storage,
};

/// How much a form may add to its file.
const MAX_FORM_BYTES: u64 = 16 * 1024;
/// Requests up to this size are read whoever sends them, so that they hear what is wrong with them.
const SMALL_BODY: u64 = 64 * 1024;
const MAX_FIELD_BYTES: usize = 4 * 1024;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// How much of a body may be in memory without being part of anything. The form is broken when nothing ends in so much.
const MAX_UNREAD_BYTES: u64 = 1024 * 1024;
/// How long the next part of a body may take to arrive.
const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 60 });
/// Whoever sends less in a second on average is cut off, to give the place to somebody else.
const SLOWEST: u64 = 32 * 1024;
/// How long the rest of a refused body is still read.
const LINGERING: Duration = Duration::from_secs(2);
/// How long an image waits until it is its turn to be converted.
const PATIENCE: Duration = Duration::from_secs(60);
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(30);
const REFUSED: &str = "UPLOAD_REFUSED";
const NOT_STORED: &str = "UPLOAD_NOT_STORED";
const NOT_AUTHORIZED: &str = "Upload not authorized";

/// Pictures are converted one after the other, because each of them takes much memory.
static CONVERSIONS: Semaphore = Semaphore::const_new(1);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/upload", post(upload))
        .route("/upload-blog-image", post(upload_blog_image))
        .layer(DefaultBodyLimit::disable())
}

/// Why a file was not taken.
#[derive(Debug)]
enum Refusal {
    /// Something is wrong with the request. Answered with what the server before said about it.
    Mistake(StatusCode, String),
    /// A failure that sites know by its code.
    Failure(AppError),
    /// No place took the file.
    NotStored,
}

type Result<T, E = Refusal> = std::result::Result<T, E>;

impl From<AppError> for Refusal {
    fn from(error: AppError) -> Self {
        Self::Failure(error)
    }
}

impl From<MultipartError> for Refusal {
    fn from(error: MultipartError) -> Self {
        tracing::info!(reason = error.body_text(), "a form with a file could not be read");
        mistake(StatusCode::BAD_REQUEST, "The form could not be read")
    }
}

#[derive(Serialize)]
struct RefusalBody {
    success: bool,
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

fn mistake(status: StatusCode, message: impl Into<String>) -> Refusal {
    Refusal::Mistake(status, message.into())
}

fn unauthorized() -> Refusal {
    mistake(StatusCode::UNAUTHORIZED, NOT_AUTHORIZED)
}

/// Words what is wrong with a token like the server before, whatever it is. Failures of the hub stay what they are.
fn unless_authorized(error: AppError) -> Refusal {
    match error {
        AppError::Unauthorized | AppError::DriveUploadEventFailed => unauthorized(),
        error => error.into(),
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let body = |error: String, code| {
            Json(RefusalBody {
                success: false,
                error,
                code,
            })
        };
        let answer = |status: StatusCode, message: String, code| {
            let report = ErrorReport {
                code,
                description: message.clone(),
            };
            (status, Extension(report), body(message, None)).into_response()
        };
        match self {
            // The statuses are those of the server before. Nothing is wrong with this one, so its log does not need them.
            Self::Mistake(status, message) if status.is_server_error() => {
                (Extension(Unrecorded), answer(status, message, REFUSED)).into_response()
            }
            Self::Mistake(status, message) => answer(status, message, REFUSED),
            Self::NotStored => answer(StatusCode::INTERNAL_SERVER_ERROR, "All storage tiers failed".to_owned(), NOT_STORED),
            Self::Failure(error) => {
                let body = body(error.to_string(), Some(error.code()));
                let (mut head, _) = error.into_response().into_parts();
                head.headers.remove(CONTENT_LENGTH);
                (head, body).into_response()
            }
        }
    }
}

#[derive(Serialize)]
struct StoredFile {
    success: bool,
    message: String,
}

#[derive(Serialize)]
struct StoredImage {
    success: bool,
    url: String,
}

/// What proves that a file may be sent.
#[derive(Clone, Default)]
struct Ticket {
    asset_id: Option<String>,
    s3_key: Option<String>,
    upload_token: Option<String>,
}

/// The texts of a ticket, none of which is empty.
#[derive(Clone, Copy)]
struct CompleteTicket<'a> {
    asset_id: &'a str,
    s3_key: &'a str,
    upload_token: &'a str,
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

struct Form {
    file: SpooledFile,
    mime_type: String,
    ticket: Ticket,
}

impl Ticket {
    /// Where the value of a field goes, unless it is no part of a ticket. The first value counts.
    fn place_of(&mut self, field: Option<&str>) -> Option<&mut Option<String>> {
        let place = match field? {
            "assetId" => &mut self.asset_id,
            "s3Key" => &mut self.s3_key,
            "uploadToken" => &mut self.upload_token,
            _ => return None,
        };
        place.is_none().then_some(place)
    }

    fn complete(&self) -> Option<CompleteTicket<'_>> {
        Some(CompleteTicket {
            asset_id: filled(self.asset_id.as_deref())?,
            s3_key: filled(self.s3_key.as_deref())?,
            upload_token: filled(self.upload_token.as_deref())?,
        })
    }

    fn require(&self) -> Result<CompleteTicket<'_>> {
        let missing = || mistake(StatusCode::BAD_REQUEST, "Missing assetId, s3Key, or uploadToken");
        self.complete().ok_or_else(missing)
    }
}

/// A body that may be refused at any time. Its rest is read for a moment then, because a connection that ends in the middle of a
/// request looks broken to the proxy, which would report that instead of the answer.
struct LingeringBody(Option<BodyDataStream>);

impl Stream for LingeringBody {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(body) = &mut self.0 else {
            return Poll::Ready(None);
        };
        let part = ready!(Pin::new(body).poll_next(context));
        if !matches!(part, Some(Ok(_))) {
            self.0 = None;
        }
        Poll::Ready(part)
    }
}

impl Drop for LingeringBody {
    fn drop(&mut self) {
        if let (Some(mut body), Ok(runtime)) = (self.0.take(), Handle::try_current()) {
            runtime.spawn(timeout(LINGERING, async move { while let Some(Ok(_)) = body.next().await {} }));
        }
    }
}

/// A request with a file in it, of which only the head was read.
struct Delivery {
    head: Parts,
    body: LingeringBody,
    /// How large the body is going to be. Browsers always say so.
    length: Option<u64>,
}

impl<S: Sync> FromRequest<S> for Delivery {
    type Rejection = Infallible;

    async fn from_request(request: Request, _: &S) -> Result<Self, Infallible> {
        let length = request.body().size_hint().exact();
        let (head, body) = request.into_parts();
        Ok(Self {
            head,
            body: LingeringBody(Some(body.into_data_stream())),
            length,
        })
    }
}

impl Delivery {
    fn length(&self) -> Result<u64> {
        self.length
            .ok_or_else(|| mistake(StatusCode::LENGTH_REQUIRED, "Content-Length is required"))
    }
}

/// How much of a body was handed out.
#[derive(Default)]
struct Handed {
    all: AtomicU64,
    /// What was handed out since something of the form was complete.
    unread: AtomicU64,
}

/// Hands out a body part by part, so that whoever reads a form cannot take all of it into memory at once. The reader would do so when
/// the client is faster than the disk, or when the end of a part never comes.
struct Paced {
    body: LingeringBody,
    handed: Arc<Handed>,
    is_resting: bool,
}

impl Stream for Paced {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.is_resting {
            self.is_resting = false;
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        let part = Pin::new(&mut self.body).poll_next(context);
        if let Poll::Ready(Some(Ok(part))) = &part {
            self.is_resting = true;
            let size = part.len() as u64;
            self.handed.all.fetch_add(size, Ordering::Relaxed);
            if self.handed.unread.fetch_add(size, Ordering::Relaxed) > MAX_UNREAD_BYTES {
                return Poll::Ready(Some(Err(axum::Error::new("a part of the form does not end"))));
            }
        }
        part
    }
}

/// Reads the parts of a form as they arrive.
struct Reader {
    handed: Arc<Handed>,
    begun_at: Instant,
}

impl Reader {
    /// Waits for the next part, but neither for a client that is gone nor for one that is far too slow.
    async fn next<T>(&self, part: impl Future<Output = Result<T, MultipartError>>) -> Result<T> {
        let earned = Duration::from_secs(self.handed.all.load(Ordering::Relaxed) / SLOWEST);
        let deadline = (self.begun_at + earned).min(Instant::now()) + SILENCE;
        let Ok(part) = timeout_at(deadline, part).await else {
            return Err(mistake(StatusCode::REQUEST_TIMEOUT, "The file took too long"));
        };
        self.handed.unread.store(0, Ordering::Relaxed);
        Ok(part?)
    }

    async fn text(&self, mut field: Field<'_>) -> Result<String> {
        let mut text = Vec::new();
        while let Some(part) = self.next(field.chunk()).await? {
            text.extend_from_slice(&part);
            if text.len() > MAX_FIELD_BYTES {
                return Err(mistake(StatusCode::BAD_REQUEST, "The form could not be read"));
            }
        }
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    async fn file(&self, mut field: Field<'_>, place: Place) -> Result<SpooledFile> {
        let mut incoming = place.receive().await?;
        while let Some(part) = self.next(field.chunk()).await? {
            incoming.write(&part).await?;
        }
        Ok(incoming.finish().await?)
    }
}

/// Reads a form with one file. When the ticket comes before the file, nothing of a file is stored that may not be sent.
async fn read_form<C>(delivery: Delivery, place: Place, check: impl FnOnce(Ticket) -> C) -> Result<Form>
where
    C: Future<Output = Result<()>>,
{
    let reader = Reader {
        handed: Arc::default(),
        begun_at: Instant::now(),
    };
    let body = Body::from_stream(Paced {
        body: delivery.body,
        handed: reader.handed.clone(),
        is_resting: false,
    });
    let no_file = || mistake(StatusCode::BAD_REQUEST, "No file provided");
    let form = Multipart::from_request(Request::from_parts(delivery.head, body), &()).await;
    let mut form = form.map_err(|_| no_file())?;
    let mut arrival = Some((place, check));
    let (mut file, mut ticket) = (None, Ticket::default());
    while let Some(field) = reader.next(form.next_field()).await? {
        // Names that end with a backslash cannot be read. Browsers name the type of files, and only of those.
        if field.name() == Some("file") && (field.file_name().is_some() || field.content_type().is_some()) {
            let Some((place, check)) = arrival.take() else {
                return Err(mistake(StatusCode::BAD_REQUEST, "The form could not be read"));
            };
            if ticket.complete().is_some() {
                check(ticket.clone()).await?;
            }
            let mime_type = field.content_type().unwrap_or_default().to_owned();
            file = Some((reader.file(field, place).await?, mime_type));
        } else if let Some(value) = ticket.place_of(field.name().map(str::to_owned).as_deref()) {
            *value = Some(reader.text(field).await?);
        }
    }
    let (file, mime_type) = file.ok_or_else(no_file)?;
    Ok(Form { file, mime_type, ticket })
}

fn is_asset_id(text: &str) -> bool {
    text.chars().all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_'))
}

/// Whether a key looks like `users/<user>/<random>/<name>`.
fn is_drive_key(key: &str) -> bool {
    let parts: Vec<_> = key.split('/').collect();
    parts.len() == 4 && parts[0] == "users" && !key.contains('\\') && !parts.iter().any(|part| matches!(*part, "" | "." | ".."))
}

/// Without the secret, this server takes no files. A copy of it for tests must not store any.
fn require_uploads(server: &UploadServer, background: &Background) -> Result<()> {
    if server.secret.is_none() {
        return Err(AppError::ServiceNotConfigured.into());
    }
    if background.is_closing() {
        return Err(AppError::ServiceUnavailable(RETRY_AFTER).into());
    }
    Ok(())
}

/// Stores a file of a user. The hub has reserved the space for it.
async fn upload(
    State(drive): State<Drive>,
    State(spool): State<Spool>,
    State(server): State<Arc<UploadServer>>,
    State(background): State<Background>,
    client: ForwardedFor,
    delivery: Delivery,
) -> Result<Json<StoredFile>> {
    require_uploads(&server, &background)?;
    let length = delivery.length()?;
    let too_large = || mistake(StatusCode::PAYLOAD_TOO_LARGE, "File too large");
    if length > drive.max_upload_bytes().saturating_add(MAX_FORM_BYTES) {
        return Err(too_large());
    }
    let is_small = length <= SMALL_BODY;
    if !is_small && !drive.expects_upload(length - MAX_FORM_BYTES, length).await? {
        return Err(unauthorized());
    }
    let queue = if is_small { Queue::Small } else { Queue::Files };
    let place = spool.take(queue, &client_key(client.address()), length).await?;
    let check = async |ticket: Ticket| {
        let ticket = ticket.require()?;
        let id = ticket.asset_id.parse().map_err(|_| unauthorized())?;
        let checked = drive.check_upload(id, ticket.s3_key, ticket.upload_token).await;
        checked.map_err(unless_authorized)
    };
    let Form { file, ticket, .. } = read_form(delivery, place, check).await?;
    if file.size() > drive.max_upload_bytes() {
        return Err(too_large());
    }
    let ticket = ticket.require()?;
    let Some(id) = ticket.asset_id.parse::<i32>().ok().filter(|id| *id > 0) else {
        let is_number = ticket.asset_id.parse::<f64>().is_ok_and(|number| number != 0.0);
        return Err(mistake(
            StatusCode::BAD_REQUEST,
            if is_number {
                "Invalid assetId"
            } else {
                "Missing assetId, s3Key, or uploadToken"
            },
        ));
    };
    if !is_drive_key(ticket.s3_key) {
        return Err(mistake(StatusCode::INTERNAL_SERVER_ERROR, "Invalid s3Key"));
    }
    let stored = drive.receive_upload(id, ticket.s3_key, ticket.upload_token, file).await;
    let tiers = stored.map_err(unless_authorized)?;
    if tiers == Tiers::default() {
        return Err(Refusal::NotStored);
    }
    Ok(Json(StoredFile {
        success: true,
        message: format!("Uploaded to {tiers}"),
    }))
}

/// Converts an image for the blog and stores it.
async fn upload_blog_image(
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    State(spool): State<Spool>,
    State(server): State<Arc<UploadServer>>,
    State(background): State<Background>,
    client: ForwardedFor,
    delivery: Delivery,
) -> Result<Json<StoredImage>> {
    require_uploads(&server, &background)?;
    let failed = |message: String| mistake(StatusCode::INTERNAL_SERVER_ERROR, message);
    let length = delivery.length()?;
    if length > MAX_IMAGE_BYTES + MAX_FORM_BYTES {
        return Err(failed(format!("File too large: {length}")));
    }
    let is_small = length <= SMALL_BODY;
    if !is_small && !server.expected_images.is_expected() {
        return Err(unauthorized());
    }
    let tokens = UploadTokens::new(server.secret.as_deref())?;
    let verify = |ticket: CompleteTicket<'_>| {
        let id = Uuid::parse_str(ticket.asset_id).map_err(|_| unauthorized())?;
        let user_id = tokens.verify(ticket.upload_token, id).map_err(unless_authorized)?;
        Ok::<_, Refusal>((id, user_id))
    };
    let queue = if is_small { Queue::Small } else { Queue::Pictures };
    let place = spool.take(queue, &client_key(client.address()), length).await?;
    let form = read_form(delivery, place, async |ticket| verify(ticket.require()?).map(drop)).await?;
    let ticket = form.ticket.require()?;
    if !is_asset_id(ticket.asset_id) {
        return Err(mistake(StatusCode::BAD_REQUEST, "Invalid assetId"));
    }
    if !image_type::is_supported(&form.mime_type) {
        return Err(failed(format!("Invalid mime type: {}", form.mime_type)));
    }
    if form.file.size() > MAX_IMAGE_BYTES {
        return Err(failed(format!("File too large: {}", form.file.size())));
    }
    if ticket.s3_key.strip_suffix(".webp") != Some(ticket.asset_id) {
        return Err(failed("Invalid s3Key".to_owned()));
    }
    let (id, uploaded_by) = verify(ticket)?;

    let webp = convert(form.file).await?;
    let storing = async move {
        let key = image_key(id);
        let image = NewImage {
            id,
            uploaded_by,
            size_bytes: i32::try_from(webp.content.len()).map_err(|error| AppError::InternalError(error.into()))?,
            width: i32::try_from(webp.width).ok(),
            height: i32::try_from(webp.height).ok(),
        };
        // A token is good for one image. Another must not take the place of the first one.
        if images::exists(&database, id).await? {
            return Err(AppError::Unauthorized);
        }
        storage.upload(&key, webp.content, images::MIME_TYPE).await?;
        let recorded = images::record(&database, &storage, image).await;
        if recorded.is_err() && !images::exists(&database, id).await? {
            storage.delete_quietly(&key).await;
        }
        recorded
    };
    let stored = background.complete("storing an image", storing).await;
    let image = stored.map_err(unless_authorized)?;
    Ok(Json(StoredImage {
        success: true,
        url: image.url,
    }))
}

/// Converts an image as soon as it is its turn.
async fn convert(file: SpooledFile) -> Result<Webp> {
    let deadline = Instant::now() + PATIENCE;
    let busy = || Refusal::from(AppError::ServiceUnavailable(RETRY_AFTER));
    let Ok(turn) = timeout_at(deadline, CONVERSIONS.acquire()).await else {
        return Err(busy());
    };
    let _turn = turn.expect("nothing closes this");
    loop {
        let file = file.clone();
        let work = move || file.read().map(|content| picture::to_webp(&content));
        match heavy::run(Domain::Blog, Lane::Large, work).await {
            Ok(webp) => {
                let webp = webp.map_err(AppError::from)?;
                return webp.map_err(|error| {
                    tracing::warn!(%error, "an image for the blog could not be converted");
                    mistake(StatusCode::INTERNAL_SERVER_ERROR, "The image could not be converted")
                });
            }
            Err(Busy) if Instant::now() < deadline => {}
            Err(Busy) => return Err(busy()),
        }
    }
}
