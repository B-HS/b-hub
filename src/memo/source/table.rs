//! Sources that are made of something that was a table before.

use uuid::Uuid;

use super::{
    NewSource,
    property::{NewProperty, PropertyChanges, PropertyType},
    value::{MAX_TEXT_CHARS, Value, ValueChanges},
};
use crate::{error::Result, memo::tree::Editor, text::truncated};

/// What the property is called that tells whether a task is done.
const DONE: &str = "완료";
const COLUMN: &str = "열";

/// A source with one property for each column. The first column has the titles.
#[derive(Clone, Debug)]
pub struct NewTable {
    pub source_id: Uuid,
    title: Option<String>,
    columns: Vec<NewProperty>,
    done: Option<NewProperty>,
}

impl NewTable {
    pub fn new(title: Option<String>, columns: Vec<String>, has_checks: bool) -> Self {
        let title = title.filter(|title| !title.is_empty());
        // Clients call it that until somebody gives it another name.
        let mut known = vec![title.clone().unwrap_or_else(|| NewProperty::title().name)];
        let mut name = |wanted: String, place: usize| {
            let wanted = if wanted.is_empty() { format!("{COLUMN} {place}") } else { wanted };
            let is_free = |name: &String| !known.iter().any(|known| known.to_lowercase() == name.to_lowercase());
            let others = (1..).map(|number| format!("{wanted} ({number})"));
            let name = std::iter::once(wanted.clone()).chain(others).find(is_free).unwrap_or(wanted);
            known.push(name.clone());
            name
        };
        let columns: Vec<_> = columns
            .into_iter()
            .enumerate()
            .map(|(index, column)| name(column, index + 2))
            .collect();
        let done = has_checks.then(|| name(DONE.to_owned(), 0));
        Self {
            source_id: Uuid::new_v4(),
            title,
            columns: columns
                .into_iter()
                .map(|name| NewProperty::plain(name, PropertyType::Text))
                .collect(),
            done: done.map(|name| NewProperty::plain(name, PropertyType::Checkbox)),
        }
    }

    /// What a line of the table has in the properties.
    pub fn values(&self, cells: Vec<String>, is_checked: bool) -> ValueChanges {
        let cells = self.columns.iter().zip(cells).filter(|(_, cell)| !cell.is_empty());
        let texts = cells.map(|(column, cell)| (column.id, Some(Value::Text(truncated(&cell, MAX_TEXT_CHARS)))));
        let done = self.done.as_ref().filter(|_| is_checked);
        texts.chain(done.map(|done| (done.id, Some(Value::Checkbox(true))))).collect()
    }
}

impl Editor<'_> {
    /// Makes the source of a new database.
    pub(in crate::memo) async fn fill_table(&mut self, database_id: &str, table: &NewTable) -> Result<()> {
        let id = self.add_source(database_id, NewSource::named(table.source_id)).await?;
        let source = self.source(&id).await?;
        if let Some(title) = &table.title
            && let Some(property) = source.living().find(|property| property.kind == PropertyType::Title)
        {
            let id = property.id.parse().unwrap_or_default();
            self.change_property(&source, id, PropertyChanges::named(title.clone())).await?;
        }
        for new in table.columns.iter().chain(&table.done) {
            let source = self.source(&id).await?;
            self.add_property(&source, new).await?;
        }
        Ok(self.space.record_source(self.connection, &id, database_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_every_column_a_name_of_its_own() {
        let columns = ["값", "", "값", "이름"].map(str::to_owned).to_vec();
        let table = NewTable::new(None, columns, true);
        let names: Vec<_> = table.columns.iter().chain(&table.done).map(|property| &*property.name).collect();
        assert_eq!(names, ["값", "열 3", "값 (1)", "이름 (1)", "완료"]);
        let values = table.values(vec!["12".to_owned(), String::new()], true);
        assert_eq!(values.len(), 2);
        assert_eq!(values[&table.columns[0].id], Some(Value::Text("12".to_owned())));
    }
}
