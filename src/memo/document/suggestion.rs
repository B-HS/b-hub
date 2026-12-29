//! Changes of a text that somebody only proposes. They are carried out when somebody who may write says so.

use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    MAX_UPDATE_BYTES,
    parse::parse,
    place::Place,
    writing::{Change, Refusal, Written, either},
};
use crate::{
    error::{AppError, Result},
    memo::Memo,
};

#[derive(Clone, Debug, Serialize, Deserialize, Validate)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Suggestion {
    /// Another text for a block, or other blocks in its place.
    Edit {
        /// The text of the block alone, without any signs. The blocks in it stay.
        #[garde(inner(length(bytes, max = MAX_UPDATE_BYTES)))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[garde(inner(length(bytes, min = 1, max = MAX_UPDATE_BYTES)), custom(either(text.is_some())))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        markdown: Option<String>,
    },
    Insert {
        #[garde(length(bytes, min = 1, max = MAX_UPDATE_BYTES))]
        markdown: String,
        #[garde(skip)]
        #[serde(default)]
        position: Place,
    },
    Delete,
}

/// A suggestion with what it was made for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Proposal {
    #[serde(flatten)]
    suggestion: Suggestion,
    /// The text of the block at that time. Nothing is carried out when there is something else now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<String>,
}

impl Suggestion {
    fn into_change(self, block_id: String) -> Result<Change> {
        let nodes = |markdown: &str| parse(markdown).map_err(Refusal::from);
        Ok(match self {
            Self::Edit { text, markdown } => Change::Edit {
                id: block_id,
                text,
                nodes: markdown.as_deref().map(nodes).transpose()?,
                is_checked: None,
            },
            Self::Insert { markdown, position } => Change::Insert {
                nodes: nodes(&markdown)?,
                place: position,
            },
            Self::Delete => Change::Delete { id: block_id },
        })
    }
}

impl Memo {
    /// Finds the block that somebody would change, and makes sure that it can be done.
    pub(in crate::memo) async fn prepare_suggestion(
        &self,
        user_id: &str,
        page_id: Uuid,
        block_id: Option<&str>,
        suggestion: Suggestion,
    ) -> Result<Proposal> {
        let block_id = match (&suggestion, block_id) {
            (
                Suggestion::Insert {
                    position: Place::After(id),
                    ..
                },
                _,
            ) => Some(id.as_str()),
            (Suggestion::Insert { .. }, _) => None,
            (_, Some(id)) => Some(id),
            (_, None) => return Err(AppError::MemoBlockNotFound),
        };
        let blocks = self.blocks(user_id, page_id).await?;
        let block = block_id.map(|id| blocks.into_iter().find(|block| block.id == id).ok_or(AppError::MemoBlockNotFound));
        let block = block.transpose()?;
        suggestion.clone().into_change(String::new())?;
        Ok(Proposal {
            before: block
                .filter(|_| !matches!(suggestion, Suggestion::Insert { .. }))
                .map(|block| block.text),
            suggestion,
        })
    }

    /// Does what somebody has proposed. Doing it again with the same name changes nothing.
    pub(in crate::memo) async fn carry_out_suggestion(
        &self,
        user_id: &str,
        page_id: Uuid,
        (id, block_id): (Uuid, Option<String>),
        proposal: Proposal,
    ) -> Result<Written> {
        if let Some(known) = self.known_writing(user_id, id).await? {
            return Ok(known);
        }
        let block_id = block_id.unwrap_or_default();
        if let Some(before) = proposal.before {
            let blocks = self.blocks(user_id, page_id).await?;
            let block = blocks.into_iter().find(|block| block.id == block_id);
            if block.ok_or(AppError::MemoBlockNotFound)?.text != before {
                return Err(AppError::MemoSuggestionStale);
            }
        }
        let change = proposal.suggestion.into_change(block_id)?;
        self.edit(user_id, page_id, id, None, change).await
    }
}
