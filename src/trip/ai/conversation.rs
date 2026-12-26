use serde::Serialize;
use serde_json::Value;
use sqlx::{MySqlConnection, query, query_as, types::Json};
use uuid::Uuid;

use super::{
    Effort, JobKind, Provider,
    failure::Failure,
    proposal::{ProposalStatus, ProposedChange, read_changes},
    provider::{Answer, MAX_MODEL_LENGTH, Usage},
    word,
};
use crate::{
    time::Timestamp,
    trip::{
        Level, Result, Trip, TripError,
        error::retry,
        input::{Checked, Fields, Input},
    },
};

const MAX_PROMPT_LENGTH: usize = 8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Writer {
    User,
    Assistant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
}

/// A question as it was submitted.
#[derive(Clone, Debug)]
pub struct NewJob {
    pub trip_id: String,
    /// Missing for the first question of a conversation.
    pub conversation_id: Option<String>,
    pub provider: Provider,
    pub model: String,
    pub effort: Option<Effort>,
    pub prompt: String,
    pub kind: JobKind,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedJob {
    pub job_id: String,
    conversation_id: String,
    message_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    id: String,
    trip_id: String,
    messages: Vec<Message>,
    jobs: Vec<Job>,
    proposals: Vec<Proposal>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    role: Writer,
    content: String,
    job_id: Option<String>,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    id: String,
    user_message_id: String,
    kind: JobKind,
    status: JobStatus,
    error_code: Option<&'static str>,
    proposal_id: Option<String>,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Proposal {
    id: String,
    job_id: String,
    trip_id: String,
    status: ProposalStatus,
    changes: Vec<ProposedChange>,
}

/// What a job has to answer.
#[derive(Debug)]
pub struct Assignment {
    pub kind: JobKind,
    pub conversation_id: String,
    pub user_id: String,
    pub trip_id: String,
    pub provider: Provider,
    pub model: String,
    pub effort: Option<Effort>,
    pub question: String,
    /// The conversation before the question.
    pub history: Vec<Said>,
}

#[derive(Debug)]
pub struct Said {
    id: String,
    pub role: Writer,
    pub content: String,
}

impl Input for NewJob {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            trip_id: fields.uuid("tripId")?,
            conversation_id: fields.get("conversationId").map(|_| fields.uuid("conversationId")).transpose()?,
            provider: word(fields, "provider")?,
            model: fields.text("model", 1..=MAX_MODEL_LENGTH)?,
            effort: match fields.get("reasoningEffort") {
                None | Some(Value::Null) => None,
                Some(_) => Some(word(fields, "reasoningEffort")?),
            },
            prompt: fields.text("prompt", 1..=MAX_PROMPT_LENGTH)?,
            kind: fields.get("kind").map_or(Ok(JobKind::Question), |_| word(fields, "kind"))?,
        })
    }
}

fn conversation_not_found() -> TripError {
    TripError::not_found("error.aiConversationNotFound")
}

impl Trip {
    /// Stores a question and queues it. If nobody starts it right away, the next run of the queue does.
    pub async fn create_ai_job(&self, user_id: &str, new: &NewJob) -> Result<QueuedJob> {
        self.authorize(&new.trip_id, user_id, Level::View).await?;
        self.check_model(user_id, new).await?;
        let [job_id, message_id] = [(); 2].map(|()| Uuid::new_v4().to_string());
        let now = Timestamp::now();
        let conversation_id = retry(async || {
            let mut transaction = self.database().begin().await?;
            let conversation_id = match &new.conversation_id {
                Some(id) => continue_conversation(&mut transaction, user_id, id, new).await?,
                None => start_conversation(&mut transaction, user_id, new).await?,
            };
            query!(
                "INSERT INTO trip_ai_message (id, conversation_id, role, content, provider, model, created_at)
                 VALUES (?, ?, 'user', ?, ?, ?, ?)",
                message_id,
                conversation_id,
                new.prompt,
                new.provider,
                new.model,
                now
            )
            .execute(&mut *transaction)
            .await?;
            query!(
                "INSERT INTO trip_ai_job (id, conversation_id, user_message_id, kind, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
                job_id,
                conversation_id,
                message_id,
                new.kind,
                now,
                now
            )
            .execute(&mut *transaction)
            .await?;
            query!(
                "INSERT INTO trip_ai_dispatch (job_id, created_at, updated_at) VALUES (?, ?, ?)",
                job_id,
                now,
                now
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(conversation_id)
        })
        .await?;
        Ok(QueuedJob {
            job_id,
            conversation_id,
            message_id,
        })
    }

    async fn check_model(&self, user_id: &str, new: &NewJob) -> Result<()> {
        let models = self.ai_models(user_id, new.provider, false).await?;
        let model = models.iter().find(|model| model.id == new.model).ok_or(Failure::ModelNotFound)?;
        if new.effort.is_some_and(|effort| !model.reasoning_efforts.contains(&effort)) {
            return Err(TripError::invalid("error.aiReasoningUnsupported"));
        }
        Ok(())
    }

    /// Shows the latest messages of a conversation with their jobs and proposals. One of somebody else counts as missing.
    pub async fn ai_conversation(&self, user_id: &str, conversation_id: &str) -> Result<Conversation> {
        let mut snapshot = self.snapshot().await?;
        let conversation = query!(
            "SELECT id, trip_id FROM trip_ai_conversation WHERE id = ? AND user_id = ?",
            conversation_id,
            user_id
        );
        let conversation = conversation
            .fetch_optional(&mut *snapshot)
            .await?
            .ok_or_else(conversation_not_found)?;
        let mut messages = query_as!(
            Message,
            r#"SELECT id, role AS "role: Writer", content, job_id, created_at FROM trip_ai_message
               WHERE conversation_id = ? ORDER BY created_at DESC LIMIT 100"#,
            conversation_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        messages.reverse();
        let rows = query!(
            r#"SELECT job.id, job.user_message_id, job.kind AS "kind: JobKind", job.status AS "status: JobStatus", job.error, job.created_at,
                      proposal.id AS "proposal_id?", proposal.trip_id AS "proposal_trip_id?",
                      proposal.status AS "proposal_status?: ProposalStatus", proposal.lease_expires_at AS "proposal_lease_expires_at?",
                      proposal.changes AS "changes?: Json<Value>"
               FROM trip_ai_job AS job LEFT JOIN trip_ai_proposal AS proposal ON proposal.job_id = job.id
               WHERE job.conversation_id = ? ORDER BY job.created_at DESC LIMIT 100"#,
            conversation_id
        )
        .fetch_all(&mut *snapshot)
        .await?;

        let (mut jobs, mut proposals) = (Vec::with_capacity(rows.len()), Vec::new());
        for row in rows {
            if let (Some(id), Some(trip_id), Some(status), Some(changes)) =
                (&row.proposal_id, row.proposal_trip_id, row.proposal_status, &row.changes)
            {
                proposals.push(Proposal {
                    id: id.clone(),
                    job_id: row.id.clone(),
                    trip_id,
                    status: ProposalStatus::read(status, row.proposal_lease_expires_at),
                    changes: read_changes(changes)?,
                });
            }
            jobs.push(Job {
                id: row.id,
                user_message_id: row.user_message_id,
                kind: row.kind,
                status: row.status,
                error_code: row.error.map(|code| Failure::stored(&code).code()),
                proposal_id: row.proposal_id,
                created_at: row.created_at,
            });
        }
        Ok(Conversation {
            id: conversation.id,
            trip_id: conversation.trip_id,
            messages,
            jobs,
            proposals,
        })
    }

    /// Reads the question of a job and the conversation up to it. What was said later is left out.
    ///
    /// The model is that of the question, because a later one may have changed that of the conversation.
    pub(super) async fn assignment(&self, job_id: &str) -> Result<Option<Assignment>> {
        let mut snapshot = self.snapshot().await?;
        let job = query!(
            r#"SELECT job.kind AS "kind: JobKind", job.conversation_id, conversation.user_id, conversation.trip_id,
                      conversation.reasoning_effort AS "effort: Effort", conversation.provider AS "current_provider: Provider",
                      conversation.model AS current_model, question.id AS question_id, question.content,
                      question.provider AS "provider: Provider", question.model, question.created_at AS asked_at
               FROM trip_ai_job AS job
               JOIN trip_ai_conversation AS conversation ON conversation.id = job.conversation_id
               JOIN trip_ai_message AS question ON question.id = job.user_message_id
               WHERE job.id = ?"#,
            job_id
        );
        let Some(job) = job.fetch_optional(&mut *snapshot).await? else {
            return Ok(None);
        };
        let mut history = query_as!(
            Said,
            r#"SELECT id, role AS "role: Writer", content FROM trip_ai_message
               WHERE conversation_id = ? AND created_at <= ? ORDER BY created_at DESC LIMIT 100"#,
            job.conversation_id,
            job.asked_at
        )
        .fetch_all(&mut *snapshot)
        .await?;
        history.retain(|said| said.id != job.question_id);
        history.reverse();
        let provider = job.provider.unwrap_or(job.current_provider);
        let is_current = provider == job.current_provider && job.model.as_ref().is_none_or(|model| *model == job.current_model);
        Ok(Some(Assignment {
            kind: job.kind,
            conversation_id: job.conversation_id,
            user_id: job.user_id,
            trip_id: job.trip_id,
            provider,
            model: job.model.unwrap_or(job.current_model),
            effort: job.effort.filter(|_| is_current),
            question: job.content,
            history,
        }))
    }
}

async fn continue_conversation(connection: &mut MySqlConnection, user_id: &str, id: &str, new: &NewJob) -> Result<String> {
    let conversation = query!("SELECT user_id, trip_id FROM trip_ai_conversation WHERE id = ? FOR UPDATE", id);
    let conversation = conversation.fetch_optional(&mut *connection).await?;
    let is_own = conversation.is_some_and(|conversation| conversation.user_id == user_id && conversation.trip_id == new.trip_id);
    if !is_own {
        return Err(conversation_not_found());
    }
    query!(
        "UPDATE trip_ai_conversation SET provider = ?, model = ?, reasoning_effort = ?, updated_at = ? WHERE id = ?",
        new.provider,
        new.model,
        new.effort,
        Timestamp::now(),
        id
    )
    .execute(connection)
    .await?;
    Ok(id.to_owned())
}

async fn start_conversation(connection: &mut MySqlConnection, user_id: &str, new: &NewJob) -> Result<String> {
    let (id, now) = (Uuid::new_v4().to_string(), Timestamp::now());
    query!(
        "INSERT INTO trip_ai_conversation (id, user_id, trip_id, provider, model, reasoning_effort, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        user_id,
        new.trip_id,
        new.provider,
        new.model,
        new.effort,
        now,
        now
    )
    .execute(connection)
    .await?;
    Ok(id)
}

pub async fn insert_answer(connection: &mut MySqlConnection, job_id: &str, assignment: &Assignment, answer: &Answer) -> sqlx::Result<()> {
    query!(
        "INSERT INTO trip_ai_message (id, conversation_id, role, content, job_id, provider, model, input_tokens, output_tokens, created_at)
         VALUES (?, ?, 'assistant', ?, ?, ?, ?, ?, ?, ?)",
        Uuid::new_v4().to_string(),
        assignment.conversation_id,
        answer.text,
        job_id,
        assignment.provider,
        assignment.model,
        answer.usage.input_tokens,
        answer.usage.output_tokens,
        Timestamp::now()
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Adds the tokens of one run to those of its job. The user has paid for them even if the answer is of no use.
pub async fn add_usage(connection: &mut MySqlConnection, job_id: &str, assignment: &Assignment, usage: Usage) -> sqlx::Result<()> {
    query!(
        "INSERT INTO trip_ai_usage (id, user_id, conversation_id, job_id, provider, model, input_tokens, output_tokens, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE input_tokens = input_tokens + VALUES(input_tokens), output_tokens = output_tokens + VALUES(output_tokens)",
        Uuid::new_v4().to_string(),
        assignment.user_id,
        assignment.conversation_id,
        job_id,
        assignment.provider,
        assignment.model,
        usage.input_tokens,
        usage.output_tokens,
        Timestamp::now()
    )
    .execute(connection)
    .await?;
    Ok(())
}
