//! What views show that are more than a list of rows. The hub works out the numbers, and clients draw them.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::query::Calculation;
use crate::{
    extract::Reason,
    memo::{filter::RowFilter, page::Color},
};

const MAX_LINES: usize = 10;
const MAX_LABEL_CHARS: usize = 100;
const MAX_CAPTION_CHARS: usize = 500;
const MAX_IN_ROW: usize = 4;
const MAX_WIDGETS: usize = 12;
/// Into how many parts the width of a dashboard is split.
const COLUMNS: u8 = 12;

/// The groups of the view are the bars, the points or the slices, and the groups inside of them are the colors.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct Chart {
    #[serde(rename = "type")]
    kind: ChartKind,
    /// How high something is. Without this it is the number of rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) value: Option<Calculation>,
    stack: Stack,
    sort: ChartSort,
    /// Whether every group also has what came before it.
    is_cumulative: bool,
    is_smooth: bool,
    is_filled: bool,
    hides_zero: bool,
    has_legend: bool,
    has_labels: bool,
    has_grid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Color>,
    height: Height,
    #[garde(length(chars, max = MAX_LABEL_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    group_label: String,
    #[garde(length(chars, max = MAX_LABEL_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    value_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[garde(length(max = MAX_LINES), dive)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    lines: Vec<ReferenceLine>,
    #[garde(length(chars, max = MAX_CAPTION_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    caption: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ChartKind {
    #[default]
    Column,
    Bar,
    Line,
    Donut,
    /// Only one number, for all rows.
    Number,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stack {
    #[default]
    Normal,
    Percent,
    SideBySide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ChartSort {
    /// In the order of the groups.
    #[default]
    Group,
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Height {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct ReferenceLine {
    value: f64,
    #[garde(length(chars, max = MAX_LABEL_CHARS))]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<Color>,
}

/// Where the rows are on a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Atlas {
    pub(super) property_id: Uuid,
    #[serde(default)]
    height: Height,
}

/// Several views at once. Each of them belongs to the dashboard, and names it as its block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(default)]
#[garde(allow_unvalidated)]
pub struct Dashboard {
    #[garde(length(max = MAX_WIDGETS), dive, custom(are_few))]
    rows: Vec<WidgetRow>,
    /// What has to be true in every view of a source. Clients send it with their queries.
    #[garde(length(max = MAX_WIDGETS), dive)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    filters: Vec<SharedFilter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct WidgetRow {
    #[serde(default)]
    height: Height,
    #[garde(length(min = 1, max = MAX_IN_ROW), dive)]
    widgets: Vec<Widget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Widget {
    view_id: Uuid,
    #[garde(range(min = 1, max = COLUMNS))]
    width: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct SharedFilter {
    source_id: Uuid,
    #[garde(dive)]
    filter: RowFilter,
}

fn are_few(rows: &[WidgetRow], (): &()) -> garde::Result {
    let widgets = rows.iter().flat_map(|row| &row.widgets);
    let ids: Vec<_> = widgets.map(|widget| widget.view_id).collect();
    let is_full = rows
        .iter()
        .any(|row| row.widgets.iter().map(|widget| u32::from(widget.width)).sum::<u32>() > COLUMNS.into());
    let is_twice = ids.iter().collect::<HashSet<_>>().len() < ids.len();
    if ids.len() > MAX_WIDGETS || is_full || is_twice {
        Err(Reason::InvalidValue.into())
    } else {
        Ok(())
    }
}

impl Dashboard {
    /// What has to be true for the rows of a source.
    pub(super) fn filters_for(&self, source_id: &str) -> impl Iterator<Item = &RowFilter> {
        let filters = self.filters.iter().filter(move |shared| shared.source_id.to_string() == source_id);
        filters.map(|shared| &shared.filter)
    }

    /// What visitors need of it. The conditions are for those who have the database.
    pub(super) fn for_visitors(self) -> Self {
        Self {
            filters: Vec::new(),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keeps_dashboards_small() {
        let widget = |width: u8| json!({ "viewId": Uuid::new_v4(), "width": width });
        let is_valid = |rows: serde_json::Value| {
            let dashboard: Dashboard = serde_json::from_value(json!({ "rows": rows })).unwrap();
            dashboard.validate().is_ok()
        };
        assert!(is_valid(
            json!([{ "widgets": [widget(6), widget(6)] }, { "height": "large", "widgets": [widget(12)] }])
        ));
        assert!(
            !is_valid(json!([{ "widgets": [widget(8), widget(6)] }])),
            "wider than there is room"
        );
        assert!(!is_valid(json!([{ "widgets": [widget(0)] }])));
        assert!(!is_valid(json!([{ "widgets": [] }])));
        let same = widget(3);
        assert!(!is_valid(json!([{ "widgets": [same, same] }])), "a view is only in one place");
    }
}
