//! Finds the parts of memos that may answer a question, by the words in it and by what it means.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use futures_util::TryStreamExt;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySql, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    filter::{Calendar, Filter},
    index::Vector,
};
use crate::{error::Result, like};

const DEFAULT_LIMIT: u32 = 12;
const MAX_LIMIT: u32 = 50;
const MAX_QUESTION_CHARS: usize = 1000;
const MAX_PAGES: usize = 100;
/// How many parts each way of looking for them finds.
const CANDIDATES: u32 = 40;
/// Pages that are only called like the question are less likely to answer it.
const TITLES: u32 = 10;
/// The first ones of a list count only a little more than those after them, so that being in both lists counts most.
const RANK_OFFSET: f64 = 60.0;
/// How many words of a question are looked for in titles.
const MAX_WORDS: usize = 10;

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct PassageQuery {
    #[garde(length(chars, min = 1, max = MAX_QUESTION_CHARS))]
    query: String,
    #[garde(dive)]
    scope: Option<Scope>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
    /// From a device that has the model of the hub itself.
    vector: Option<Vector>,
}

/// Where somebody looks for an answer. Without anything, that is everywhere.
#[derive(Clone, Debug, Default, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
pub struct Scope {
    #[garde(inner(length(max = MAX_PAGES)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    page_ids: Option<Vec<Uuid>>,
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    filter: Option<Filter>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passages {
    /// Whether they were found by what they mean as well, or by their words alone.
    pub used_vectors: bool,
    pub items: Vec<Passage>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Passage {
    #[serde(skip)]
    pub chunk_id: u64,
    pub page_id: String,
    pub page_title: String,
    /// Where it begins.
    pub block_id: Option<String>,
    pub content: String,
}

/// What everything that looks for parts has in common.
struct Place<'a> {
    space_id: &'a str,
    user_id: &'a str,
    scope: Option<&'a Scope>,
    calendar: Calendar,
}

impl Place<'_> {
    /// Adds which pages count. The query calls the page `page`, and its row in `memo_search` `search`.
    fn push_to(&self, query: &mut QueryBuilder<MySql>) {
        query
            .push(" WHERE page.space_id = ")
            .push_bind(self.space_id.to_owned())
            .push(" AND page.kind = 'page' AND page.trashed_at IS NULL AND page.archived_at IS NULL AND page.is_template = FALSE");
        let Some(scope) = self.scope else { return };
        if let Some(ids) = &scope.page_ids {
            query
                .push(" AND page.id IN (SELECT id FROM JSON_TABLE(")
                .push_bind(Json(ids.clone()))
                .push(", '$[*]' COLUMNS (id varchar(36) PATH '$')) AS chosen)");
        }
        if let Some(filter) = &scope.filter {
            query.push(" AND ");
            filter.push_to(query, self.user_id, self.calendar);
        }
    }
}

const FROM_CHUNKS: &str = " FROM memo_chunk AS chunk JOIN memo_page AS page ON page.id = chunk.page_id
    LEFT JOIN memo_search AS search ON search.page_id = page.id";

impl Memo {
    pub async fn passages(&self, user_id: &str, query: PassageQuery) -> Result<Passages> {
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let vector = query.vector.map(|Vector(vector)| vector);
        self.find_passages(user_id, &query.query, query.scope.as_ref(), limit, vector).await
    }

    pub(super) async fn find_passages(
        &self,
        user_id: &str,
        question: &str,
        scope: Option<&Scope>,
        limit: u32,
        vector: Option<Vec<u8>>,
    ) -> Result<Passages> {
        let space = self.space(user_id).await?;
        let settings = self.settings(user_id).await?;
        let place = Place {
            space_id: &space.id,
            user_id,
            scope,
            calendar: Calendar::new(settings.time_zone, settings.week_starts_on),
        };
        let vector = match vector {
            Some(vector) => Some(vector),
            None => self.vector_of(&space.id, question).await?,
        };
        let mut lists = vec![self.with_words(&place, question).await?, self.with_title(&place, question).await?];
        let nearest = match &vector {
            Some(vector) => self.nearest(&place, vector).await?,
            None => vec![],
        };
        let used_vectors = !nearest.is_empty();
        lists.push(nearest);
        let ids = merge(&lists, limit as usize);
        Ok(Passages {
            used_vectors,
            items: self.passages_in_order(&ids).await?,
        })
    }

    /// Looks for pairs of letters of the question. Parts with many of them that are rare elsewhere come first.
    async fn with_words(&self, place: &Place<'_>, question: &str) -> sqlx::Result<Vec<u64>> {
        let mut query = QueryBuilder::new("SELECT chunk.id");
        query.push(FROM_CHUNKS);
        place.push_to(&mut query);
        query
            .push(" AND MATCH(chunk.content) AGAINST(")
            .push_bind(question.to_owned())
            .push(") ORDER BY MATCH(chunk.content) AGAINST(")
            .push_bind(question.to_owned())
            .push(") DESC, chunk.id LIMIT ")
            .push_bind(CANDIDATES);
        query.build_query_scalar().fetch_all(&self.database).await
    }

    /// The beginnings of pages that are called like something in the question.
    async fn with_title(&self, place: &Place<'_>, question: &str) -> sqlx::Result<Vec<u64>> {
        let words = question.split_whitespace().filter(|word| word.chars().count() > 1);
        let patterns: Vec<_> = words.take(MAX_WORDS).map(like::containing).collect();
        if patterns.is_empty() {
            return Ok(vec![]);
        }
        let mut query = QueryBuilder::new("SELECT chunk.id");
        query.push(FROM_CHUNKS);
        place.push_to(&mut query);
        query.push(" AND chunk.position = 0 AND (FALSE");
        for pattern in &patterns {
            query.push(" OR page.title LIKE ").push_bind(pattern.clone());
        }
        query.push(") ORDER BY (0");
        for pattern in &patterns {
            query.push(" + (page.title LIKE ").push_bind(pattern.clone()).push(")");
        }
        query.push(") DESC, page.updated_at DESC, chunk.id LIMIT ").push_bind(TITLES);
        query.build_query_scalar().fetch_all(&self.database).await
    }

    /// Compares the vector of a question with those of all parts. They are read one after the other, so it takes no memory to speak of.
    async fn nearest(&self, place: &Place<'_>, vector: &[u8]) -> Result<Vec<u64>> {
        let model = self.index_models().await?.current;
        let mut query = QueryBuilder::new("SELECT chunk.id, known.vector");
        query.push(FROM_CHUNKS);
        query
            .push(
                " JOIN memo_embedding AS known ON known.chunk_id = chunk.id AND known.content_hash = chunk.content_hash AND known.model = ",
            )
            .push_bind(model);
        place.push_to(&mut query);
        let mut rows = query.build_query_as::<(u64, Vec<u8>)>().fetch(&self.database);
        let mut nearest = BinaryHeap::new();
        while let Some((id, other)) = rows.try_next().await? {
            if let Some(likeness) = likeness(vector, &other) {
                nearest.push(Reverse((likeness, id)));
                if nearest.len() > CANDIDATES as usize {
                    nearest.pop();
                }
            }
        }
        Ok(nearest.into_sorted_vec().into_iter().map(|Reverse((_, id))| id).collect())
    }

    pub(super) async fn passages_in_order(&self, ids: &[u64]) -> sqlx::Result<Vec<Passage>> {
        let passages = sqlx::query_as!(
            Passage,
            r#"SELECT chunk.id AS chunk_id, page.id AS page_id, page.title AS page_title, chunk.block_id, chunk.content
               FROM memo_chunk AS chunk JOIN memo_page AS page ON page.id = chunk.page_id
               WHERE chunk.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id bigint unsigned PATH '$')) AS found)"#,
            Json(ids)
        );
        let passages = passages.fetch_all(&self.database).await?;
        let mut passages: HashMap<_, _> = passages.into_iter().map(|passage| (passage.chunk_id, passage)).collect();
        Ok(ids.iter().filter_map(|id| passages.remove(id)).collect())
    }
}

/// How much two vectors point the same way. Those of texts that the model could not read have none.
fn likeness(one: &[u8], other: &[u8]) -> Option<i32> {
    (one.len() == other.len()).then(|| {
        let pairs = one.iter().zip(other);
        pairs
            .map(|(one, other)| i32::from(one.cast_signed()) * i32::from(other.cast_signed()))
            .sum()
    })
}

/// Puts together what was found in different ways. What is far ahead in one list or somewhere in several comes first.
fn merge(lists: &[Vec<u64>], limit: usize) -> Vec<u64> {
    let mut scores: HashMap<u64, f64> = HashMap::new();
    for list in lists {
        for (rank, id) in (1_u32..).zip(list) {
            *scores.entry(*id).or_default() += 1.0 / (RANK_OFFSET + f64::from(rank));
        }
    }
    let mut ids: Vec<_> = scores.into_iter().collect();
    ids.sort_by(|(one_id, one), (other_id, other)| other.total_cmp(one).then(one_id.cmp(other_id)));
    ids.into_iter().take(limit).map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_what_was_found_twice() {
        assert_eq!(merge(&[vec![1, 2, 3], vec![9, 3]], 3), [3, 1, 9]);
        assert_eq!(merge(&[vec![], vec![]], 3), Vec::<u64>::new());
    }

    #[test]
    fn compares_directions() {
        let to_bytes = |numbers: [i8; 2]| numbers.map(i8::cast_unsigned);
        assert_eq!(likeness(&to_bytes([127, 0]), &to_bytes([127, 0])), Some(127 * 127));
        assert_eq!(likeness(&to_bytes([127, 0]), &to_bytes([-127, 0])), Some(-127 * 127));
        assert_eq!(likeness(&to_bytes([127, 0]), &[]), None);
    }
}
