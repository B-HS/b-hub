use maud::{Html, ToHtml, html};

use super::filters::{Filters, Paging};

const PAGE_SIZES: [u32; 3] = [20, 50, 100];
const VISIBLE_PAGES: u32 = 5;
pub const NO_DATA: &str = "데이터가 없습니다.";

/// The heading of a table column and the class of its cells.
pub struct Column(&'static str, Option<&'static str>);

pub fn column(heading: &'static str) -> Column {
    Column(heading, None)
}

impl Column {
    pub fn class(self, class: &'static str) -> Self {
        Self(self.0, Some(class))
    }
}

pub fn cell(content: impl ToHtml) -> Html {
    html! { (content) }
}

pub fn table<const COLUMNS: usize>(columns: &[Column; COLUMNS], rows: impl IntoIterator<Item = [Html; COLUMNS]>, nothing: &str) -> Html {
    let mut rows = rows.into_iter().peekable();
    html! {
        div.table-wrap {
            div.table-scroll {
                table.t {
                    thead {
                        tr {
                            @for Column(heading, class) in columns { th class=[class] { (heading) } }
                        }
                    }
                    tbody {
                        @if rows.peek().is_none() {
                            tr {
                                td colspan=(COLUMNS) { div.empty { (nothing) } }
                            }
                        }
                        @for row in rows {
                            tr {
                                @for (Column(_, class), content) in columns.iter().zip(row) { td class=[class] { (content) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Tone {
    Default,
    Secondary,
    Outline,
    Success,
    Muted,
    Destructive,
}

pub fn badge(tone: Tone, label: impl ToHtml) -> Html {
    let tone: &str = tone.into();
    html! { span class={ "badge " (tone) } { (label) } }
}

/// Shows whether visitors see something.
pub fn visibility(is_hidden: bool) -> Html {
    if is_hidden {
        badge(Tone::Destructive, "hidden")
    } else {
        badge(Tone::Success, "visible")
    }
}

/// Shows whether something is in use.
pub fn activity(is_active: bool, otherwise: &str) -> Html {
    if is_active {
        badge(Tone::Success, "active")
    } else {
        badge(Tone::Muted, otherwise)
    }
}

/// Shows how some work has ended, or that it is still going on.
pub fn outcome(status: &str) -> Html {
    let tone = match status {
        "completed" | "success" | "ready" => Tone::Success,
        "failed" | "error" => Tone::Destructive,
        _ => Tone::Secondary,
    };
    badge(tone, status)
}

/// Shows the state of a connection to a provider of AI models.
pub fn connection_status(status: &str) -> Html {
    let tone = match status {
        "active" => Tone::Success,
        "reauth_required" => Tone::Destructive,
        _ => Tone::Muted,
    };
    badge(tone, status)
}

/// Tells whether something applies.
pub fn yes_no(value: bool) -> &'static str {
    if value { "YES" } else { "NO" }
}

pub fn stat(label: &str, value: impl ToHtml, note: Option<String>) -> Html {
    html! {
        div.card.stat {
            span.label { (label) }
            span.value { (value) }
            @if let Some(note) = note { span.delta { (note) } }
        }
    }
}

/// Shows a secret that will not be shown again.
pub fn revealed(label: &str, secret: &str, note: &str) -> Html {
    html! {
        div.banner.ok {
            div.card-title-sm { (label) }
            div.mono.prewrap { (secret) }
            div.text-muted.mt-sm { (note) }
        }
    }
}

/// One field of the form above a list. Its value comes from the address of the page.
pub enum Field<'a> {
    Text {
        name: &'a str,
        label: &'a str,
        hint: &'a str,
    },
    Number {
        name: &'a str,
        label: &'a str,
    },
    Date {
        name: &'a str,
        label: &'a str,
    },
    Choice {
        name: &'a str,
        label: &'a str,
        options: &'a [(&'a str, &'a str)],
    },
    /// How many rows to show.
    Size(Paging),
}

pub fn filter_bar(path: &str, filters: &Filters, fields: &[Field<'_>]) -> Html {
    let value = |name| filters.text(name).unwrap_or_default();
    let input = |kind: &str, name: &str, label: &str, value: &str, hint: Option<&str>| {
        html! {
            label for={ "f-" (name) } { (label) }
            input id={ "f-" (name) } class="input" type=(kind) name=(name) value=(value) placeholder=[hint];
        }
    };
    html! {
        form.filter-bar method="get" action=(path) {
            @for field in fields {
                div.field {
                    @match field {
                        Field::Text { name, label, hint } => (input("text", name, label, value(name), Some(hint))),
                        Field::Number { name, label } => (input("number", name, label, value(name), None)),
                        Field::Date { name, label } => (input("date", name, label, value(name), None)),
                        Field::Size(paging) => (input("number", "size", "Page size", &paging.size.to_string(), None)),
                        Field::Choice { name, label, options } => {
                            label for={ "f-" (name) } { (label) }
                            select id={ "f-" (name) } class="select" name=(name) {
                                @for (option, label) in *options {
                                    option value=(option) selected[filters.text(name) == Some(option)] { (label) }
                                }
                            }
                        }
                    }
                }
            }
            button.btn type="submit" { "적용" }
        }
    }
}

fn page_link(address: &str, label: impl ToHtml, description: &str, is_current: bool, is_disabled: bool) -> Html {
    html! {
        a class={ "btn sm " (if is_current { "default" } else { "outline" }) @if is_disabled { " disabled" } }
            aria-disabled=[is_disabled.then_some("true")] aria-current=[is_current.then_some("page")] aria-label=(description)
            href=(if is_disabled { "#" } else { address }) { (label) }
    }
}

/// Links to the other pages of a list. The named filters are kept.
pub fn pagination(path: &str, filters: &Filters, names: &[&str], paging: Paging, total: i64) -> Html {
    let size = i64::from(paging.size);
    let last = u32::try_from(((total + size - 1) / size).max(1)).unwrap_or(u32::MAX);
    let current = paging.page.min(last);
    let first_visible = current
        .saturating_sub(VISIBLE_PAGES / 2)
        .min(last.saturating_sub(VISIBLE_PAGES - 1))
        .max(1);
    let last_visible = last.min(first_visible + VISIBLE_PAGES - 1);
    let from = if total == 0 { 0 } else { i64::from(current - 1) * size + 1 };
    let to = (i64::from(current) * size).min(total);
    let page = |page: u32| filters.address(path, names, Paging { page, ..paging });
    let sized = |size: u32| filters.address(path, names, Paging { page: 1, size });
    html! {
        div.pagination {
            span.summary { (from) "–" (to) " / " (total) " (page " (current) " / " (last) ")" }
            div.page-size {
                span.page-size-label { "표시" }
                @for size in PAGE_SIZES {
                    (page_link(&sized(size), size, &format!("페이지당 {size}개"), size == paging.size, false))
                }
            }
            div.nav {
                (page_link(&page(1), "처음", "처음 페이지", false, current == 1))
                (page_link(&page(current.saturating_sub(1)), "이전", "이전 페이지", false, current == 1))
                @if first_visible > 1 { span.ellipsis { "…" } }
                @for number in first_visible..=last_visible {
                    (page_link(&page(number), number, &format!("{number} 페이지"), number == current, false))
                }
                @if last_visible < last { span.ellipsis { "…" } }
                (page_link(&page(current.saturating_add(1)), "다음", "다음 페이지", false, current == last))
                (page_link(&page(last), "끝", "마지막 페이지", false, current == last))
            }
        }
    }
}
