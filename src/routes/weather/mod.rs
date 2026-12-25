mod admin;

use std::time::Instant;

use axum::{
    Extension, Router,
    extract::{OriginalUri, Request, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, USER_AGENT},
    },
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{delete, get, patch},
};
use chrono::TimeDelta;
use garde::Validate;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, ErrorReport, InvalidField, Result},
    extract::{CurrentUser, ForwardedFor, Id, Permitted, Reason, ValidJson, ValidQuery},
    response::Success,
    state::SharedKma,
    weather::{
        Coordinates, CreatedWeatherKey, CurrentWeather, ForecastKind, Grid, Location, Locations, ShortForecast, UltraForecast,
        WeatherKeySummary, WeatherKeys, WeatherRequest,
    },
};

const KEY_HEADER: &str = "x-weather-key";
const LOCATIONS_CACHE: HeaderValue = HeaderValue::from_static("private, max-age=3600");
const JSON: HeaderValue = HeaderValue::from_static("application/json");
const MAX_KEYWORD_LENGTH: usize = 100;

pub fn router(state: AppState) -> Router<AppState> {
    let forecasts = Router::new()
        .route("/current", get(current))
        .route("/ultra-short", get(ultra_short))
        .route("/short-term", get(short_term))
        .route("/version", get(version))
        .route("/locations", get(list_locations))
        .route("/locations/convert", get(convert))
        .route("/locations/{keyword}", get(search_locations))
        .route_layer(from_fn_with_state(state, require_key));

    Router::new()
        .route("/keys", get(list_keys).post(create_key))
        .route("/keys/{id}", delete(delete_key))
        .route("/keys/{id}/limit", patch(set_key_limit))
        .merge(forecasts)
        .nest("/admin", admin::router())
}

/// Admits requests with a valid `X-Weather-Key` and counts them against its quota.
async fn require_key(
    State(keys): State<WeatherKeys>,
    ForwardedFor(client_ip): ForwardedFor,
    OriginalUri(uri): OriginalUri,
    request: Request,
    next: Next,
) -> Result<Response> {
    let provided = read_header(&request, KEY_HEADER).ok_or(AppError::WeatherKeyInvalid)?;
    let user_agent = read_header(&request, USER_AGENT.as_str());
    let endpoint = percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    let key = keys.authenticate(&provided).await?;

    let started_at = Instant::now();
    let response = next.run(request).await;
    keys.record(
        key,
        WeatherRequest {
            endpoint,
            grid: response.extensions().get().copied(),
            status: response.status().as_u16(),
            client_ip,
            user_agent,
            duration_ms: started_at.elapsed().as_millis().try_into().unwrap_or(i32::MAX),
            error_code: response.extensions().get::<ErrorReport>().map(|report| report.code),
        },
    );
    Ok(response)
}

fn read_header(request: &Request, name: &str) -> Option<String> {
    request.headers().get(name)?.to_str().ok().map(str::to_owned)
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct PlaceQuery {
    #[garde(range(min = 1, max = 149))]
    nx: Option<i32>,
    #[garde(range(min = 1, max = 253))]
    ny: Option<i32>,
    location: Option<String>,
}

impl PlaceQuery {
    fn grid(&self) -> Result<Grid> {
        if let (Some(x), Some(y)) = (self.nx, self.ny) {
            return Ok(Grid { x, y });
        }
        self.location
            .as_deref()
            .filter(|name| !name.is_empty())
            .and_then(|name| Locations::get().search(name).next())
            .map(Location::grid)
            .ok_or(AppError::WeatherInvalidGrid)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Current {
    grid_x: i32,
    grid_y: i32,
    base_date: String,
    base_time: String,
    #[serde(flatten)]
    weather: CurrentWeather,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Forecasts<T> {
    grid_x: i32,
    grid_y: i32,
    forecasts: Vec<T>,
}

impl<T> Forecasts<T> {
    fn new(grid: Grid, forecasts: Vec<T>) -> Success<Self> {
        Success(Self {
            grid_x: grid.x,
            grid_y: grid.y,
            forecasts,
        })
    }
}

/// An answer about a cell. The cell is recorded with the request, even when there is no forecast for it.
type AboutCell<T> = (Extension<Grid>, Result<Success<T>>);

async fn current(State(kma): State<SharedKma>, ValidQuery(place): ValidQuery<PlaceQuery>) -> Result<AboutCell<Current>> {
    let grid = place.grid()?;
    let found = kma.observations(ForecastKind::Current, grid).await;
    let weather = found.map(|(announcement, observations)| {
        Success(Current {
            grid_x: grid.x,
            grid_y: grid.y,
            base_date: announcement.date,
            base_time: announcement.time,
            weather: CurrentWeather::from_observations(&observations),
        })
    });
    Ok((Extension(grid), weather))
}

async fn ultra_short(
    State(kma): State<SharedKma>,
    ValidQuery(place): ValidQuery<PlaceQuery>,
) -> Result<AboutCell<Forecasts<UltraForecast>>> {
    let grid = place.grid()?;
    let found = kma.observations(ForecastKind::UltraShort, grid).await;
    let forecasts = found.map(|(_, observations)| Forecasts::new(grid, UltraForecast::from_observations(&observations)));
    Ok((Extension(grid), forecasts))
}

async fn short_term(
    State(kma): State<SharedKma>,
    ValidQuery(place): ValidQuery<PlaceQuery>,
) -> Result<AboutCell<Forecasts<ShortForecast>>> {
    let grid = place.grid()?;
    let found = kma.observations(ForecastKind::ShortTerm, grid).await;
    let forecasts = found.map(|(_, observations)| Forecasts::new(grid, ShortForecast::from_observations(&observations)));
    Ok((Extension(grid), forecasts))
}

#[derive(Clone, Copy, Deserialize, strum::AsRefStr)]
#[serde(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
enum FileType {
    Odam,
    Vsrt,
    Shrt,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct VersionQuery {
    ftype: FileType,
}

async fn version(State(kma): State<SharedKma>, ValidQuery(query): ValidQuery<VersionQuery>) -> Result<Success<Value>> {
    Ok(Success(kma.version(query.ftype.as_ref()).await?))
}

async fn list_locations(headers: HeaderMap) -> Response {
    let locations = Locations::get();
    let caching = [(ETAG, HeaderValue::from_static(&locations.etag)), (CACHE_CONTROL, LOCATIONS_CACHE)];
    if headers.get(IF_NONE_MATCH).is_some_and(|etag| etag == locations.etag.as_str()) {
        return (StatusCode::NOT_MODIFIED, caching).into_response();
    }
    (caching, [(CONTENT_TYPE, JSON)], locations.json.as_str()).into_response()
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ConvertQuery {
    lat: Option<f64>,
    lon: Option<f64>,
    grid_x: Option<i32>,
    grid_y: Option<i32>,
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum Converted {
    ToGrid {
        grid_x: i32,
        grid_y: i32,
        nearest_location: Option<&'static Location>,
    },
    ToCoordinates {
        latitude: f64,
        longitude: f64,
        location: Option<&'static Location>,
    },
}

async fn convert(ValidQuery(query): ValidQuery<ConvertQuery>) -> Result<Success<Converted>> {
    let locations = Locations::get();
    if let (Some(latitude), Some(longitude)) = (query.lat, query.lon) {
        let coordinates = Coordinates { latitude, longitude };
        let grid = Grid::from(coordinates);
        return Ok(Success(Converted::ToGrid {
            grid_x: grid.x,
            grid_y: grid.y,
            nearest_location: locations.nearest(coordinates),
        }));
    }
    let (Some(x), Some(y)) = (query.grid_x, query.grid_y) else {
        return Err(AppError::WeatherInvalidGrid);
    };
    let grid = Grid { x, y };
    let Coordinates { latitude, longitude } = Coordinates::from(grid);
    Ok(Success(Converted::ToCoordinates {
        latitude,
        longitude,
        location: locations.at(grid),
    }))
}

async fn search_locations(Id(keyword): Id<String>) -> Result<Success<Vec<&'static Location>>> {
    if keyword.chars().count() > MAX_KEYWORD_LENGTH {
        let keyword = InvalidField::new("keyword", Reason::TooLong).with_limit(MAX_KEYWORD_LENGTH);
        return Err(AppError::invalid_fields(vec![keyword]));
    }
    Ok(Success(Locations::get().search(&keyword).collect()))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct NewKey {
    #[garde(length(chars, max = 100))]
    name: Option<String>,
    #[garde(inner(range(min = 1, max = 365)))]
    expires_in_days: Option<i64>,
}

#[derive(Serialize)]
struct Deleted {
    deleted: bool,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct KeyLimit {
    #[garde(range(min = 1, max = 100_000))]
    daily_limit: i32,
}

#[derive(Serialize)]
struct Updated {
    updated: bool,
}

async fn list_keys(CurrentUser(user): CurrentUser, State(keys): State<WeatherKeys>) -> Result<Success<Vec<WeatherKeySummary>>> {
    Ok(Success(keys.list(&user.id).await?))
}

async fn create_key(
    CurrentUser(user): CurrentUser,
    State(keys): State<WeatherKeys>,
    ValidJson(input): ValidJson<NewKey>,
) -> Result<Success<CreatedWeatherKey>> {
    let lifetime = input.expires_in_days.map(TimeDelta::days);
    keys.create(&user.id, input.name.as_deref(), lifetime).await.map(Success)
}

async fn delete_key(CurrentUser(user): CurrentUser, State(keys): State<WeatherKeys>, Id(id): Id) -> Result<Success<Deleted>> {
    keys.delete(&user.id, id).await?;
    Ok(Success(Deleted { deleted: true }))
}

async fn set_key_limit(
    _: Permitted<resource::Weather, action::Write>,
    State(keys): State<WeatherKeys>,
    Id(id): Id,
    ValidJson(limit): ValidJson<KeyLimit>,
) -> Result<Success<Updated>> {
    keys.set_daily_limit(id, limit.daily_limit).await?;
    Ok(Success(Updated { updated: true }))
}
