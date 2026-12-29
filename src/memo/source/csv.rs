//! Rows as a table that spreadsheets read and write.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Source,
    calculate::Calculator,
    convert::{convert, read_number},
    property::{NewProperty, Property, PropertyType},
    query::Plan,
    value::{MAX_TEXT_CHARS, Value, ValueChanges},
    view::View,
};
use crate::{
    error::{AppError, Result, retry_locked},
    memo::{
        Memo,
        access::Role,
        filter::Calendar,
        formula::Clock,
        mutation::split,
        page::{MAX_TITLE_CHARS, NewPage, Page},
        space::Space,
        tree::Editor,
    },
};

/// How many bytes of a table come with one request. Clients send longer ones in parts.
const MAX_CSV_BYTES: usize = 1_000_000;
const MAX_LINES: usize = 500;
const MAX_COLUMNS: usize = 100;
/// With more different words than this, a column is a text and not a choice.
const MAX_CHOICES: usize = 20;
const MAX_CHOICE_CHARS: usize = 50;
/// Lets spreadsheets know that the letters are in UTF-8.
const MARK: char = '\u{feff}';

#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct CsvImport {
    /// Names the request, so that sending it again does not add the rows once more.
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// The first line has the names of the properties.
    #[garde(length(bytes, min = 1, max = MAX_CSV_BYTES))]
    csv: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvReceipt {
    source: Source,
    row_count: usize,
    /// How many cells say something that their property cannot say.
    lost_count: usize,
}

pub struct CsvExport {
    pub title: String,
    pub text: String,
}

/// Reads a table with commas, semicolons or tabs between the cells.
fn parse(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix(MARK).unwrap_or(text);
    let first = text.lines().next().unwrap_or_default();
    let count = |separator: &char| first.matches(*separator).count();
    let separator = [',', ';', '\t'].into_iter().rev().max_by_key(count).unwrap_or(',');
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut cell = String::new();
    let mut is_quoted = false;
    let mut signs = text.chars().peekable();
    while let Some(sign) = signs.next() {
        match sign {
            // Two of them stand for one that belongs to the text.
            '"' if is_quoted && signs.peek() == Some(&'"') => {
                signs.next();
                cell.push('"');
            }
            '"' if is_quoted => is_quoted = false,
            '"' if cell.is_empty() => is_quoted = true,
            '\r' if !is_quoted && signs.peek() == Some(&'\n') => {}
            '\n' | '\r' if !is_quoted => {
                line.push(std::mem::take(&mut cell));
                lines.push(std::mem::take(&mut line));
            }
            sign if sign == separator && !is_quoted => line.push(std::mem::take(&mut cell)),
            sign => cell.push(sign),
        }
    }
    if !cell.is_empty() || !line.is_empty() {
        line.push(cell);
        lines.push(line);
    }
    lines.retain(|line| line.iter().any(|cell| !cell.trim().is_empty()));
    lines
}

fn write_line(cells: impl Iterator<Item = String>, text: &mut String) {
    for (index, cell) in cells.enumerate() {
        if index > 0 {
            text.push(',');
        }
        if cell.contains([',', '"', '\n', '\r']) {
            text.push('"');
            text.push_str(&cell.replace('"', "\"\""));
            text.push('"');
        } else {
            text.push_str(&cell);
        }
    }
    text.push_str("\r\n");
}

/// Writes a date as the database would say it. The end of a period stands behind a tilde.
fn read_period(text: &str, clock: Clock) -> Option<String> {
    let ends = text.split('~').map(|end| clock.parse(end).map(String::from));
    ends.collect::<Option<Vec<_>>>()
        .filter(|ends| ends.len() <= 2)
        .map(|ends| ends.join("/"))
}

/// What a column most likely has in it.
fn guess(cells: &[&str], clock: Clock) -> PropertyType {
    let cells: Vec<_> = cells.iter().map(|cell| cell.trim()).filter(|cell| !cell.is_empty()).collect();
    let all = |is_fine: &dyn Fn(&str) -> bool| !cells.is_empty() && cells.iter().all(|cell| is_fine(cell));
    if all(&|cell| read_number(cell).is_some()) {
        return PropertyType::Number;
    }
    if all(&|cell| read_period(cell, clock).is_some()) {
        return PropertyType::Date;
    }
    if all(&|cell| matches!(&*cell.to_lowercase(), "true" | "false" | "yes" | "no")) {
        return PropertyType::Checkbox;
    }
    if all(&|cell| cell.starts_with("https://") || cell.starts_with("http://")) {
        return PropertyType::Url;
    }
    let choices: HashSet<_> = cells.iter().collect();
    let is_short = all(&|cell| cell.chars().count() <= MAX_CHOICE_CHARS && !cell.contains('\n'));
    if is_short && choices.len() <= MAX_CHOICES && choices.len() * 2 <= cells.len() {
        PropertyType::Select
    } else {
        PropertyType::Text
    }
}

/// The name of something that a request makes. It is always the same for the same request.
fn name_in(request_id: Uuid, index: usize) -> Uuid {
    let digest = Sha256::digest(format!("{request_id}/{index}"));
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}

/// Whether somebody can write into a property as a text.
fn is_writable(kind: PropertyType) -> bool {
    kind.is_written() && !matches!(kind, PropertyType::Person | PropertyType::Files | PropertyType::Relation)
}

impl Editor<'_> {
    /// Finds the property that a column belongs to, or makes one.
    async fn property_for(&mut self, source_id: &str, name: &str, id: Uuid, cells: &[&str], clock: Clock) -> Result<Property> {
        let source = self.source(source_id).await?;
        let wanted = name.to_lowercase();
        if let Some(known) = source.living().find(|property| property.name.to_lowercase() == wanted) {
            return Ok(known.clone());
        }
        // Only the lock of the database keeps users from new properties, and never from new rows.
        let source = self.unlocked(source_id).await?;
        let new = NewProperty {
            id,
            ..NewProperty::plain(name.to_owned(), guess(cells, clock))
        };
        self.add_property(&source, &new).await?;
        self.property(source_id, &id.to_string()).await
    }

    async fn import(&mut self, source_id: Uuid, import: CsvImport, clock: Clock) -> Result<CsvReceipt> {
        let source = self.source(&source_id.to_string()).await?;
        if source.trashed_at.is_some() {
            return Err(AppError::MemoPageInTrash);
        }
        let mut lines = parse(&import.csv).into_iter();
        let header = lines.next().unwrap_or_default();
        let lines: Vec<_> = lines.collect();
        if lines.len() > MAX_LINES || header.len() > MAX_COLUMNS {
            return Err(AppError::MemoLimitReached);
        }
        let title = source.living().find(|property| property.kind == PropertyType::Title);
        let is_title = |name: &String| title.is_some_and(|title| title.name.to_lowercase() == name.trim().to_lowercase());
        let title_place = header.iter().position(is_title).unwrap_or(0);
        let mut rows = vec![ValueChanges::new(); lines.len()];
        let mut lost_count = 0;
        for (place, name) in header.iter().enumerate().filter(|(place, _)| *place != title_place) {
            let cells: Vec<_> = lines.iter().map(|line| line.get(place).map_or("", |cell| cell.trim())).collect();
            let name: String = name.trim().chars().take(super::property::MAX_NAME_CHARS).collect();
            let name = if name.is_empty() { format!("열 {}", place + 1) } else { name };
            let property = self
                .property_for(&source.id, &name, name_in(import.id, MAX_LINES + place), &cells, clock)
                .await?;
            if !is_writable(property.kind) {
                continue;
            }
            let written = cells.iter().enumerate().filter(|(_, cell)| !cell.is_empty()).map(|(index, cell)| {
                let period = if property.kind == PropertyType::Date {
                    read_period(cell, clock)
                } else {
                    None
                };
                let text = period.unwrap_or_else(|| cell.chars().take(MAX_TEXT_CHARS).collect());
                (index.to_string(), Value::Text(text))
            });
            let as_text = Property {
                kind: PropertyType::Text,
                ..property.clone()
            };
            let converted = convert(&as_text, property.kind, written.collect());
            lost_count += converted.lost_count;
            self.insert_options(&property, &converted.new_options).await?;
            let id: Uuid = property.id.parse().unwrap_or_default();
            for (index, value) in converted.values {
                rows[index.parse::<usize>().unwrap_or_default()].insert(id, Some(value));
            }
        }
        let row_count = rows.len();
        for (index, (line, values)) in lines.iter().zip(rows).enumerate() {
            let title = line.get(title_place).map_or("", |title| title.trim());
            let title = title.chars().take(MAX_TITLE_CHARS).collect();
            self.create(NewPage::row(name_in(import.id, index), source_id, title, values))
                .await?;
        }
        self.space.record_source(self.connection, &source.id, &source.database_id).await?;
        Ok(CsvReceipt {
            source: self.source(&source.id).await?,
            row_count,
            lost_count,
        })
    }
}

impl Memo {
    /// Adds the lines of a table to a source as rows. Columns without a property get one.
    pub async fn import_csv(&self, user_id: &str, source_id: Uuid, import: CsvImport) -> Result<CsvReceipt> {
        // Columns without a property get one.
        let owner_id = self.home(user_id, source_id, Role::Editor).await?.user_id;
        let calendar = self.calendar(user_id, None).await?;
        retry_locked(|| self.try_import(user_id, &owner_id, source_id, import.clone(), calendar)).await?
    }

    async fn try_import(
        &self,
        user_id: &str,
        owner_id: &str,
        source_id: Uuid,
        import: CsvImport,
        calendar: Calendar,
    ) -> sqlx::Result<Result<CsvReceipt>> {
        let clock = Clock {
            zone: calendar.zone,
            now: calendar.now,
        };
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        match split(editor.import(source_id, import, clock).await)? {
            Ok(receipt) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.tell(&space);
                Ok(Ok(receipt))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// Writes every row that a view shows, with the columns that it shows. Without a view, that is everything.
    pub async fn export_csv(&self, user_id: &str, source_id: Uuid, view_id: Option<Uuid>) -> Result<CsvExport> {
        let space = self.home(user_id, source_id, Role::Viewer).await?;
        let hidden = self.rows_kept_from(user_id, &space, source_id, view_id).await?;
        let calendar = self.calendar(user_id, None).await?;
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, &space.id, &source_id.to_string()).await?;
        let view = match view_id {
            Some(id) => Some(View::find(&mut connection, user_id, &space.id, &id.to_string()).await?),
            None => None,
        };
        if view.as_ref().is_some_and(|view| view.source_id.as_ref() != Some(&source.id)) {
            return Err(AppError::MemoViewNotFound);
        }
        let database = Page::find(&mut connection, &space.id, &source.database_id).await?;
        let mut calculator = Calculator::new(&mut connection, &space.id, source.clone(), calendar, true).await?;
        let seen = calculator.seen(&source);
        let mut plan = Plan::of_everything(view.as_ref(), &seen, calendar)?;
        plan.hidden = hidden;
        let ids = plan.ids(&mut connection, (user_id, &space.id), &seen, &mut calculator).await?;
        let columns = view.map_or_default(|view| view.config.columns());
        let (titles, others): (Vec<_>, Vec<_>) = source.living().partition(|property| property.kind == PropertyType::Title);
        let mut others: Vec<_> = others
            .into_iter()
            .filter(|property| columns.is_empty() || columns.contains(&property.id))
            .collect();
        others.sort_by_key(|property| columns.iter().position(|id| *id == property.id));
        let properties: Vec<_> = titles.into_iter().chain(others).collect();
        let property_ids: Vec<Uuid> = properties.iter().filter_map(|property| property.id.parse().ok()).collect();
        let texts = calculator.texts(&mut connection, &property_ids, &ids).await?;
        drop(connection);
        let mut text = String::from(MARK);
        write_line(properties.iter().map(|property| property.name.clone()), &mut text);
        let mut texts: HashMap<_, _> = texts;
        for id in &ids {
            let cells = property_ids
                .iter()
                .map(|property_id| texts.remove(&(*property_id, id.clone())).unwrap_or_default());
            write_line(cells, &mut text);
        }
        let title = if source.title.is_empty() { database.title } else { source.title };
        Ok(CsvExport { title, text })
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;
    use crate::memo::source::value::Moment;

    #[test]
    fn reads_what_spreadsheets_write() {
        let text = "\u{feff}이름,메모\r\n\"양말, 두꺼운 것\",\"그가 \"\"좋다\"\"고\n했다\"\r\n\r\n모자,\r\n";
        let lines = parse(text);
        assert_eq!(
            lines,
            [
                vec!["이름", "메모"],
                vec!["양말, 두꺼운 것", "그가 \"좋다\"고\n했다"],
                vec!["모자", ""]
            ]
        );
        assert_eq!(parse("a\tb\n1,5\t2"), [["a", "b"], ["1,5", "2"]]);
        assert_eq!(parse("a;b\n1;2"), [["a", "b"], ["1", "2"]]);
        let mut written = String::new();
        for line in &lines {
            write_line(line.iter().cloned(), &mut written);
        }
        assert_eq!(parse(&written), lines);
    }

    #[test]
    fn guesses_what_is_in_a_column() {
        let clock = Clock {
            zone: chrono_tz::Asia::Seoul,
            now: Utc::now(),
        };
        for (cells, kind) in [
            (vec!["1,200", "", "3.5"], PropertyType::Number),
            (vec!["2027-02-03", "2027-02-03 ~ 2027-02-05"], PropertyType::Date),
            (vec!["true", "FALSE"], PropertyType::Checkbox),
            (vec!["https://example.com"], PropertyType::Url),
            (vec!["집", "일", "집", "일"], PropertyType::Select),
            (vec!["집", "일"], PropertyType::Text),
            (vec![""], PropertyType::Text),
        ] {
            assert_eq!(guess(&cells, clock), kind, "{cells:?}");
        }
        assert_eq!(read_period("2027-02-03 10:00", clock).as_deref(), Some("2027-02-03T01:00:00.000Z"));
        assert!(matches!(clock.parse("2027-02-03"), Some(Moment::Day(_))));
    }
}
