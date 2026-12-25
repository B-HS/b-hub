use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use percent_encoding::utf8_percent_encode;

use super::{checkbox, delete_button};
use crate::{
    AppState, PublicUrl,
    calendar::{Calendar, EventContent, Group, NewSubscription},
    error::{AppError, Result},
    pages::{
        format::{mono, or_dash, time},
        input::Input,
        page::{Action, Form, Heading, ManagePage, Problem, finish},
        widgets::{Tone, badge, cell, column, switch, table},
    },
    public_url::CaldavUrl,
    time::Timestamp,
    uri::COMPONENT,
};

const EVENTS: &str = "/manage/calendar/events";
const GROUPS: &str = "/manage/calendar/groups";
const SUBSCRIPTION: &str = "/manage/calendar/subscription";
const DEFAULT_COLOR: &str = "#3b82f6";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/calendar/events", get(events).post(create_event))
        .route("/calendar/events/{uid}", get(event))
        .route("/calendar/events/{uid}/update", post(update_event))
        .route("/calendar/events/{uid}/delete", post(delete_event))
        .route("/calendar/groups", get(groups).post(create_group))
        .route("/calendar/groups/{id}/update", post(update_group))
        .route("/calendar/groups/{id}/delete", post(delete_group))
        .route("/calendar/subscription", get(subscription).post(subscribe))
        .route("/calendar/subscription/regenerate", post(replace_token))
        .route("/calendar/subscription/regenerate-ics", post(replace_ics_token))
}

fn event_path(uid: &str) -> String {
    format!("{EVENTS}/{}", utf8_percent_encode(uid, COMPONENT))
}

fn event_fields(groups: &[Group], event: Option<&EventContent>) -> Html {
    let text = |read: fn(&EventContent) -> Option<&str>| event.and_then(read).unwrap_or_default();
    let instant = |read: fn(&EventContent) -> Timestamp| {
        event.map_or_else(String::new, |event| read(event).utc().format("%Y-%m-%dT%H:%M").to_string())
    };
    let group_id = event.and_then(|event| event.group_id.as_ref());
    html! {
        div.hstack.wrap {
            div.field.field-grow {
                label for="ev-summary" { "Summary" }
                input #ev-summary.input.input-block name="summary" required maxlength="500" value=(text(|event| Some(&event.summary)));
            }
            div.field { (checkbox("isAllDay", "All day", event.is_some_and(|event| event.is_all_day))) }
        }
        div.hstack.wrap {
            div.field {
                label for="ev-dtstart" { "Start" }
                input #ev-dtstart.input type="datetime-local" name="dtstart" required value=(instant(|event| event.dtstart));
            }
            div.field {
                label for="ev-dtend" { "End" }
                input #ev-dtend.input type="datetime-local" name="dtend" required value=(instant(|event| event.dtend));
            }
            div.field {
                label for="ev-group" { "Group" }
                select #ev-group.select name="groupId" {
                    option value="" { "없음" }
                    @for group in groups {
                        option value=(group.id) selected[group_id == Some(&group.id)] { (group.name) }
                    }
                }
            }
        }
        div.field {
            label for="ev-location" { "Location (선택)" }
            input #ev-location.input.input-block name="location" maxlength="500" value=(text(|event| event.location.as_deref()));
        }
        div.field {
            label for="ev-description" { "Description (선택)" }
            textarea #ev-description.input.input-block name="description" rows="3" { (text(|event| event.description.as_deref())) }
        }
    }
}

/// Reads what was entered about an event. Everything the form does not show is taken from the current event.
fn entered_event(form: &Form, current: Option<EventContent>) -> Result<EventContent, Problem> {
    let instant = |name| form.number::<Timestamp>(name).ok_or(Problem::Validation);
    let summary = form.text("summary").ok_or(Problem::Validation)?.to_owned();
    let (dtstart, dtend) = (instant("dtstart")?, instant("dtend")?);
    let owned = |name| form.text(name).map(str::to_owned);
    Ok(EventContent {
        is_all_day: form.is_checked("isAllDay"),
        description: owned("description"),
        location: owned("location"),
        group_id: owned("groupId"),
        summary: summary.clone(),
        dtstart,
        dtend,
        ..current.unwrap_or_else(|| EventContent::new(summary, dtstart, dtend))
    })
}

async fn events(ManagePage(page): ManagePage, State(calendar): State<Calendar>) -> Result<Response> {
    let (events, groups) = tokio::try_join!(calendar.events(&page.user.id), calendar.groups(&page.user.id))?;
    let content = html! {
        div.card {
            h2.card-title { "새 이벤트" }
            form.form-stack method="post" action=(EVENTS) {
                (page.csrf_field())
                (event_fields(&groups, None))
                div { button.btn type="submit" { "생성" } }
            }
        }
        (table(
            &[
                column("Summary"),
                column("Start").class("nowrap"),
                column("End").class("nowrap"),
                column("All day"),
                column("Group"),
                column(""),
            ],
            events.iter().map(|event| [
                html! { a href=(event_path(&event.uid)) { (event.content.summary) } },
                cell(time(event.content.dtstart)),
                cell(time(event.content.dtend)),
                or_dash(event.content.is_all_day.then(|| badge(Tone::Outline, "Y"))),
                or_dash(event.content.group_id.as_ref()),
                delete_button(&page, EVENTS, utf8_percent_encode(&event.uid, COMPONENT), "삭제"),
            ]),
            "이벤트가 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Events",
            subtitle: "캘린더 이벤트",
            path: EVENTS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_event(ManagePage(page): ManagePage, State(calendar): State<Calendar>, form: Form) -> Response {
    let create = async {
        let content = entered_event(&form, None)?;
        calendar.check_group(&page.user.id, content.group_id.as_deref()).await?;
        calendar.create_event(&page.user.id, content).await?;
        Ok(())
    };
    finish(EVENTS, create.await)
}

async fn event(ManagePage(page): ManagePage, State(calendar): State<Calendar>, Path(uid): Path<String>) -> Result<Response> {
    let event = match calendar.event(&page.user.id, &uid).await {
        Ok(event) => event,
        Err(error) => return Ok(finish(EVENTS, Err(error.into()))),
    };
    let groups = calendar.groups(&page.user.id).await?;
    let content = html! {
        div.card {
            h2.card-title { "이벤트 수정" }
            form.form-stack method="post" action={ (event_path(&event.uid)) "/update" } {
                (page.csrf_field())
                (event_fields(&groups, Some(&event.content)))
                div { button.btn type="submit" { "저장" } }
            }
        }
        div.card { (delete_button(&page, EVENTS, utf8_percent_encode(&event.uid, COMPONENT), "이벤트 삭제")) }
    };
    let heading = Heading {
        title: "Event detail",
        subtitle: &event.content.summary,
        path: EVENTS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

async fn update_event(ManagePage(page): ManagePage, State(calendar): State<Calendar>, Path(uid): Path<String>, form: Form) -> Response {
    let event = match calendar.event(&page.user.id, &uid).await {
        Ok(event) => event,
        Err(error) => return finish(EVENTS, Err(error.into())),
    };
    let update = async {
        let content = entered_event(&form, Some(event.content.clone()))?;
        if content.group_id != event.content.group_id {
            calendar.check_group(&page.user.id, content.group_id.as_deref()).await?;
        }
        calendar.update_event(&page.user.id, &event.uid, |_| Ok(content)).await?;
        Ok(())
    };
    finish(&event_path(&uid), update.await)
}

async fn delete_event(ManagePage(page): ManagePage, State(calendar): State<Calendar>, Path(uid): Path<String>, _: Form) -> Response {
    finish(EVENTS, calendar.delete_event(&page.user.id, &uid).await.map_err(Problem::from))
}

async fn groups(ManagePage(page): ManagePage, State(calendar): State<Calendar>) -> Result<Response> {
    let groups = calendar.groups(&page.user.id).await?;
    let content = html! {
        div.card {
            h3.card-title-sm { "새 그룹" }
            form.form-inline method="post" action=(GROUPS) {
                (page.csrf_field())
                div.field.field-grow {
                    label for="grp-name" { "Name" }
                    input #grp-name.input.input-block name="name" required maxlength="255";
                }
                div.field {
                    label for="grp-color" { "Color" }
                    input #grp-color.input name="color" required maxlength="50" value=(DEFAULT_COLOR);
                }
                button.btn type="submit" { "생성" }
            }
        }
        (table(
            &[column("Name"), column("Color"), column("Sort").class("num"), column("Visible"), column("수정"), column("")],
            groups.iter().map(|group| [
                cell(&group.name),
                mono(&group.color),
                cell(group.sort_order),
                switch(group.is_visible, "Y", "N"),
                html! {
                    form.form-inline method="post" action={ (GROUPS) "/" (group.id) "/update" } {
                        (page.csrf_field())
                        input.input name="name" value=(group.name);
                        input.input name="color" value=(group.color);
                        (checkbox("isVisible", "표시", group.is_visible))
                        button.btn.sm.outline type="submit" { "저장" }
                    }
                },
                delete_button(&page, GROUPS, &group.id, "삭제"),
            ]),
            "그룹이 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Groups",
            subtitle: "캘린더 그룹",
            path: GROUPS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_group(ManagePage(page): ManagePage, State(calendar): State<Calendar>, form: Form) -> Response {
    let new = Input::default()
        .with("name", form.text("name"))
        .with("color", form.text("color"))
        .check();
    let outcome = match new {
        Ok(new) => calendar.create_group(page.user.id, new).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(GROUPS, outcome)
}

async fn update_group(ManagePage(page): ManagePage, State(calendar): State<Calendar>, Path(id): Path<String>, form: Form) -> Response {
    let changes = Input::default()
        .with("name", form.text("name"))
        .with("color", form.text("color"))
        .with("isVisible", form.is_checked("isVisible"))
        .check();
    let outcome = match changes {
        Ok(changes) => calendar
            .change_group(&page.user.id, &id, changes)
            .await
            .map(drop)
            .map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(GROUPS, outcome)
}

async fn delete_group(ManagePage(page): ManagePage, State(calendar): State<Calendar>, Path(id): Path<String>, _: Form) -> Response {
    finish(GROUPS, calendar.delete_group(&page.user.id, &id, None).await.map_err(Problem::from))
}

async fn subscription(
    ManagePage(page): ManagePage,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
) -> Result<Response> {
    let subscription = match calendar.subscription(&page.user.id).await {
        Ok(subscription) => Some(subscription),
        Err(AppError::CalendarSubscriptionNotFound) => None,
        Err(error) => return Err(error),
    };
    let replace = |name: &str, label, question| {
        page.action(&Action {
            path: format!("{SUBSCRIPTION}/{name}"),
            label,
            question: Some(question),
            ..Action::default()
        })
    };
    let content = html! {
        @if let Some(subscription) = subscription {
            div.card {
                h2.card-title { "구독 정보" }
                dl.kv {
                    dt { "Name" }
                    dd { (or_dash(subscription.name)) }
                    dt { "Active" }
                    dd { (if subscription.is_active { "Y" } else { "N" }) }
                    dt { "CalDAV URL" }
                    dd.mono.prewrap { (caldav_url.calendar(&subscription.token)) }
                    dt { "ICS URL" }
                    dd.mono.prewrap { (public_url.to(&format!("/api/calendar/{}", subscription.ics_token))) }
                    dt { "Last accessed" }
                    dd { (time(subscription.last_accessed_at)) }
                }
            }
            div.card {
                h3.card-title-sm { "토큰 재발급" }
                div.row-actions {
                    (replace("regenerate", "CalDAV 토큰 재발급", "기존 CalDAV URL이 무효화됩니다. 계속할까요?"))
                    (replace("regenerate-ics", "ICS 토큰 재발급", "기존 ICS URL이 무효화됩니다. 계속할까요?"))
                }
            }
        } @else {
            div.card {
                p.text-muted { "아직 구독이 없습니다." }
                form.form-inline method="post" action=(SUBSCRIPTION) {
                    (page.csrf_field())
                    div.field.field-grow {
                        label for="sub-name" { "Name (선택)" }
                        input #sub-name.input.input-block name="name" maxlength="255" placeholder="Schedule";
                    }
                    button.btn type="submit" { "구독 생성" }
                }
            }
        }
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Subscription",
            subtitle: "캘린더 구독 (CalDAV/ICS)",
            path: SUBSCRIPTION,
            ..Heading::default()
        },
        &content,
    ))
}

async fn subscribe(ManagePage(page): ManagePage, State(calendar): State<Calendar>, form: Form) -> Response {
    let new = NewSubscription {
        name: form.text("name").map(str::to_owned),
    };
    let subscribed = calendar.subscribe(&page.user.id, new).await;
    finish(SUBSCRIPTION, subscribed.map(drop).map_err(Problem::from))
}

async fn replace_token(ManagePage(page): ManagePage, State(calendar): State<Calendar>, _: Form) -> Response {
    let replaced = calendar.replace_token(&page.user.id).await;
    finish(SUBSCRIPTION, replaced.map(drop).map_err(Problem::from))
}

async fn replace_ics_token(ManagePage(page): ManagePage, State(calendar): State<Calendar>, _: Form) -> Response {
    let replaced = calendar.replace_ics_token(&page.user.id).await;
    finish(SUBSCRIPTION, replaced.map(drop).map_err(Problem::from))
}
