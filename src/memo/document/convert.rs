//! Turns a table or a list in a text into a database. Every line of it becomes a row, and a block that shows the rows takes its place.

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    BASIC_VERSION, MAX_DOCUMENT_BYTES,
    block::{Outline, Titles},
    content::{Document, check_update},
    copy::compose,
    node::Node,
    writing::{PageUpdate, Written, with_status},
};
use crate::{
    error::{AppError, Result, retry_locked},
    memo::{
        Memo,
        access::Role,
        mutation::split,
        page::{NewPage, Page},
        source::NewTable,
        space::Space,
        tree::Editor,
    },
};

/// How many lines become rows at once. Each of them is a page of its own.
const MAX_LINES: usize = 200;
const MAX_TITLE_CHARS: usize = 255;
const MAX_COLUMN_CHARS: usize = 100;

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct BlockConversion {
    /// Names the database, so that sending the request again does not make another.
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[serde(rename = "kind")]
    _kind: BlockTarget,
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    #[serde(default)]
    title: String,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BlockTarget {
    Database,
}

#[derive(Debug, Serialize)]
pub struct ConvertedBlock {
    /// The database.
    page: Page,
    /// What became of the text that the block was in. The new block is the only one that is named there.
    #[serde(flatten)]
    written: Written,
}

/// What a table or a list has in it.
#[derive(Debug, Default, PartialEq)]
struct Sheet {
    /// The name of the first column, which has the titles.
    title: Option<String>,
    columns: Vec<String>,
    lines: Vec<Line>,
    /// Whether the lines can be done.
    has_checks: bool,
}

#[derive(Debug, Default, PartialEq)]
struct Line {
    title: String,
    cells: Vec<String>,
    is_checked: bool,
    /// What has no place in a cell, such as a picture.
    body: Vec<Node>,
}

/// A row with its text, ready to be stored.
#[derive(Clone)]
struct ReadyRow {
    page: NewPage,
    text: Option<std::sync::Arc<PageUpdate>>,
}

impl Memo {
    pub async fn convert_block(
        &self,
        user_id: &str,
        page_id: Uuid,
        block_id: String,
        conversion: BlockConversion,
    ) -> Result<ConvertedBlock> {
        let id = conversion.id;
        if let Some(written) = self.known_writing(user_id, id).await? {
            let (page, _) = self.open_page(user_id, &id.to_string(), Role::Viewer).await?;
            return Ok(ConvertedBlock { page, written });
        }
        let owner_id = self.open(user_id, &page_id.to_string(), Role::Editor).await?.space.user_id;
        let stored = self.stored(user_id, page_id).await?;
        let pages = self.pages_in(&stored).await?;
        let titles = self.titles(user_id, &pages).await?;
        let room = MAX_DOCUMENT_BYTES.saturating_sub(stored.size as usize);
        // The table can be found by its name before and after, but a list has none of its own.
        let new_block_id = Uuid::new_v4().to_string();
        let block = Node::new("childPage").with("id", json!(new_block_id)).with("pageId", json!(id));
        let taken = stored.with(move |state, updates| {
            let document = Document::load(state, updates)?;
            let mut nodes = document.nodes();
            let sheet = take_sheet(&mut nodes, &block_id, &block, &titles).ok_or(AppError::MemoBlockNotFound)?;
            let ((), content) = document.change(&titles, |editor, body| {
                editor.is_exact = true;
                editor.rewrite(body, &nodes);
            });
            if content.len() > room {
                return Err(AppError::MemoDocumentTooLarge);
            }
            check_update(state, updates, &content)?;
            Ok((sheet, content))
        });
        let (sheet, content) = taken.await?;
        if sheet.lines.len() > MAX_LINES {
            return Err(AppError::MemoLimitReached);
        }
        let table = NewTable::new(sheet.title, sheet.columns, sheet.has_checks);
        let mut rows = Vec::with_capacity(sheet.lines.len());
        for line in sheet.lines {
            let row_id = Uuid::new_v4();
            let values = table.values(line.cells, line.is_checked);
            let title = line.title.chars().take(MAX_TITLE_CHARS).collect();
            rows.push(ReadyRow {
                page: NewPage::row(row_id, table.source_id, title, values),
                text: compose(row_id, line.body).await?.map(Into::into),
            });
        }
        let update = PageUpdate {
            page_id,
            schema_version: BASIC_VERSION,
            content,
        };
        let database = NewPage::database(id, page_id, conversion.title);
        let store = || self.try_convert_block((user_id, &owner_id), &update, &database, &table, &rows, &new_block_id);
        let converted = retry_locked(store).await??;
        for text in rows.iter().filter_map(|row| row.text.as_ref()) {
            self.projector.schedule(self.clone(), text.page_id);
        }
        self.projector.schedule(self.clone(), page_id);
        Ok(converted)
    }

    async fn try_convert_block(
        &self,
        (user_id, owner_id): (&str, &str),
        update: &PageUpdate,
        database: &NewPage,
        table: &NewTable,
        rows: &[ReadyRow],
        block_id: &str,
    ) -> sqlx::Result<Result<ConvertedBlock>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let id = database.id();
        let page_id = update.page_id.to_string();
        let work = async {
            let mut editor = Editor {
                connection: &mut transaction,
                space: &mut space,
                user_id,
            };
            let page = editor.create(database.clone()).await?;
            editor.fill_table(&page.id, table).await?;
            editor.embed_view(&page_id, block_id, &table.source_id.to_string()).await?;
            for row in rows {
                let mut editor = Editor {
                    connection: &mut transaction,
                    space: &mut space,
                    user_id,
                };
                editor.create(row.page.clone()).await?;
                if let Some(text) = &row.text {
                    text.write(&mut transaction, &mut space, user_id, Uuid::new_v4()).await?;
                }
            }
            let receipt = update.write(&mut transaction, &mut space, user_id, id).await?;
            let written = Written::new(receipt.revision, space.seq, vec![block_id.to_owned()]);
            let page = Page::find(&mut transaction, &space.id, &page.id).await?;
            Ok((ConvertedBlock { page, written }, receipt))
        };
        let (converted, receipt) = match split(work.await)? {
            Ok(converted) => converted,
            Err(refusal) => return Ok(Err(refusal)),
        };
        sqlx::query!(
            "INSERT INTO memo_mutation (user_id, id, response) VALUES (?, ?, ?)",
            user_id,
            id.to_string(),
            Json(with_status(&converted.written))
        )
        .execute(&mut *transaction)
        .await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live
            .written(update.page_id, (receipt.revision, receipt.schema_version), &update.content);
        self.tell(&space);
        Ok(Ok(converted))
    }
}

/// Finds a table, or the list that an item is in, and puts another block in its place.
fn take_sheet(nodes: &mut [Node], id: &str, block: &Node, titles: &Titles) -> Option<Sheet> {
    for node in nodes {
        let is_it = match &*node.kind {
            "table" => node.string("id") == Some(id),
            "bulletList" | "orderedList" | "taskList" => node.children.iter().any(|item| item.string("id") == Some(id)),
            _ => false,
        };
        if is_it {
            let node = std::mem::replace(node, block.clone());
            return Some(if &*node.kind == "table" {
                read_table(node, titles)
            } else {
                read_list(node, titles)
            });
        }
        if let Some(sheet) = take_sheet(&mut node.children, id, block, titles) {
            return Some(sheet);
        }
    }
    None
}

fn read_table(table: Node, titles: &Titles) -> Sheet {
    let mut sheet = Sheet::default();
    let is_header = |row: &Node| !row.children.is_empty() && row.children.iter().all(|cell| &*cell.kind == "tableHeader");
    let has_header = table.is("hasHeaderRow") || table.children.first().is_some_and(is_header);
    let mut rows = table.children.into_iter();
    if has_header && let Some(header) = rows.next() {
        let mut names = header.children.iter().map(|cell| text_of(&cell.children, titles));
        sheet.title = names.next();
        sheet.columns = names.collect();
    }
    for row in rows {
        let mut line = Line::default();
        for (place, cell) in row.children.into_iter().enumerate() {
            let text = text_of(&cell.children, titles);
            if place == 0 {
                line.title = one_line(&text);
            } else {
                line.cells.push(text);
            }
            // Only letters fit into a property.
            line.body.extend(
                cell.children
                    .into_iter()
                    .filter(|node| !matches!(&*node.kind, "paragraph" | "heading")),
            );
        }
        while sheet.columns.len() < line.cells.len() {
            sheet.columns.push(String::new());
        }
        sheet.lines.push(line);
    }
    for name in sheet.title.iter_mut().chain(&mut sheet.columns) {
        *name = one_line(name).chars().take(MAX_COLUMN_CHARS).collect();
    }
    sheet
}

fn read_list(list: Node, titles: &Titles) -> Sheet {
    let has_checks = &*list.kind == "taskList";
    let lines = list.children.into_iter().map(|item| {
        let is_checked = item.is("checked");
        let mut blocks = item.children.into_iter();
        let title = blocks.next().map_or_default(|first| text_of(&[first], titles));
        Line {
            title: one_line(&title),
            cells: Vec::new(),
            is_checked,
            body: blocks.collect(),
        }
    });
    Sheet {
        lines: lines.collect(),
        has_checks,
        ..Sheet::default()
    }
}

fn text_of(nodes: &[Node], titles: &Titles) -> String {
    let blocks = Outline::read(nodes, titles).blocks;
    blocks.into_iter().map(|block| block.text).collect::<Vec<_>>().join("\n")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memo::document::parse::parse;

    fn sheet(markdown: &str, find: impl Fn(&[Node]) -> String) -> (Sheet, Vec<Node>) {
        let mut nodes = parse(markdown).unwrap_or_default();
        let id = find(&nodes);
        let block = Node::new("childPage");
        let sheet = take_sheet(&mut nodes, &id, &block, &Titles::new()).expect("it is there");
        (sheet, nodes)
    }

    #[test]
    fn reads_tables_and_lists() {
        let id_of = |node: &Node| node.string("id").unwrap_or_default().to_owned();
        let (table, left) = sheet(
            "앞\n\n| 책 | 값 |\n| --- | --- |\n| 가 | 12<br>원 |\n| **나** |  |\n\n뒤",
            |nodes| id_of(&nodes[1]),
        );
        assert_eq!((table.title.as_deref(), &*table.columns), (Some("책"), &["값".to_owned()][..]));
        let lines: Vec<_> = table.lines.iter().map(|line| (&*line.title, &*line.cells[0])).collect();
        assert_eq!(lines, [("가", "12\n원"), ("나", "")]);
        assert_eq!(
            left.iter().map(|node| &*node.kind).collect::<Vec<_>>(),
            ["paragraph", "childPage", "paragraph"]
        );

        let (list, left) = sheet("- [x] 하나\n  - [ ] 안쪽\n- [ ] 둘", |nodes| id_of(&nodes[0].children[1]));
        assert!(list.has_checks);
        let lines: Vec<_> = list
            .lines
            .iter()
            .map(|line| (&*line.title, line.is_checked, line.body.len()))
            .collect();
        assert_eq!(lines, [("하나", true, 1), ("둘", false, 0)]);
        assert_eq!(left.len(), 1);
    }
}
