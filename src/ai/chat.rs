use std::time::Instant;

use async_stream::try_stream;
use futures_util::{Stream, TryStreamExt};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::QueryBuilder;

use super::{
    Ai, ProviderName,
    connection::UsableConnection,
    prompt::Preamble,
    provider::{ChatMessage, Completion, Question, Role, failed},
    stream::StreamEvent,
    usage::Tokens,
};
use crate::{
    error::{AppError, Result},
    logs::{NewLogEvent, Severity},
    sql::push_list,
    time::Timestamp,
};

const HISTORY_LENGTH: u32 = 50;
const SERVICE: &str = "b-hub-ai";
const PARAGRAPH: &str = "\n\n";

/// The next message of a conversation.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewMessage {
    #[garde(length(chars, min = 1, max = 100_000))]
    content: String,
    /// Instructions that apply to this message only.
    #[garde(inner(length(chars, max = 100_000)))]
    context: Option<String>,
    #[serde(default)]
    #[garde(length(max = 8))]
    attachment_ids: Vec<i32>,
    #[garde(inner(length(chars, min = 1, max = 100)))]
    model_id: Option<String>,
    #[garde(inner(range(min = 1, max = 32_000)))]
    max_tokens: Option<u32>,
    #[garde(inner(range(min = 0.0, max = 2.0)))]
    temperature: Option<f64>,
}

/// A question outside of any conversation.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewCompletion {
    provider: ProviderName,
    #[garde(length(chars, min = 1, max = 100))]
    model_id: String,
    #[garde(length(min = 1, max = 100), dive)]
    messages: Vec<CompletionMessage>,
    #[serde(default)]
    #[garde(length(max = 50))]
    prompt_ids: Vec<i32>,
    #[garde(inner(length(chars, max = 50)))]
    feature_key: Option<String>,
    #[garde(inner(range(min = 1, max = 32_000)))]
    max_tokens: Option<u32>,
    #[garde(inner(range(min = 0.0, max = 2.0)))]
    temperature: Option<f64>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct CompletionMessage {
    role: Role,
    #[garde(length(chars, min = 1, max = 100_000))]
    content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Missing outside of conversations, because the answer is not stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<Role>,
    pub content: String,
    pub model_id: String,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    duration_ms: u32,
}

pub enum ChatEvent {
    Delta(String),
    Done(Answer),
}

/// What is needed to ask a question and to record the answer.
struct Prepared {
    connection: UsableConnection,
    usage: Usage,
}

/// Where a question came from, for the log.
#[derive(Clone)]
struct Usage {
    kind: Kind,
    details: Map<String, Value>,
}

#[derive(Clone, Copy)]
enum Kind {
    Chat,
    Completion,
}

impl Kind {
    fn codes(self) -> (&'static str, &'static str) {
        match self {
            Self::Chat => ("AI_CHAT_COMPLETED", "AI_CHAT_FAILED"),
            Self::Completion => ("AI_COMPLETION_COMPLETED", "AI_COMPLETION_FAILED"),
        }
    }
}

/// A message to store in a conversation once it is answered.
struct Exchange {
    session_id: String,
    content: String,
    attachment_ids: Vec<i32>,
}

fn join(parts: impl IntoIterator<Item = String>) -> Option<String> {
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(PARAGRAPH))
}

fn details(fields: Value) -> Map<String, Value> {
    match fields {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

impl Answer {
    fn new(completion: Completion, started_at: Instant) -> Self {
        Self {
            id: None,
            role: None,
            content: completion.content,
            model_id: completion.model_id,
            input_tokens: completion.input_tokens,
            output_tokens: completion.output_tokens,
            duration_ms: started_at.elapsed().as_millis().try_into().unwrap_or(u32::MAX),
        }
    }
}

impl Ai {
    pub async fn send_message(&self, user_id: &str, session_id: &str, message: NewMessage) -> Result<Answer> {
        let (prepared, question, exchange) = self.prepare_message(user_id, session_id, message).await?;
        let started_at = Instant::now();
        let completion = self.ask(&prepared, question).await?;
        let mut answer = Answer::new(completion, started_at);
        answer.id = Some(self.store_exchange(&exchange, &answer).await?);
        answer.role = Some(Role::Assistant);
        self.record_success(&prepared, &answer);
        Ok(answer)
    }

    pub async fn complete(&self, user_id: &str, completion: NewCompletion) -> Result<Answer> {
        let (prepared, question) = self.prepare_completion(user_id, completion).await?;
        let started_at = Instant::now();
        let answer = Answer::new(self.ask(&prepared, question).await?, started_at);
        self.record_success(&prepared, &answer);
        Ok(answer)
    }

    /// Answers a message while the model is still writing. The exchange is stored at the end.
    pub async fn stream_message(
        &self,
        user_id: &str,
        session_id: &str,
        message: NewMessage,
    ) -> Result<impl Stream<Item = Result<ChatEvent>> + Send + use<>> {
        let (prepared, question, exchange) = self.prepare_message(user_id, session_id, message).await?;
        self.stream(prepared, question, Some(exchange)).await
    }

    pub async fn stream_completion(
        &self,
        user_id: &str,
        completion: NewCompletion,
    ) -> Result<impl Stream<Item = Result<ChatEvent>> + Send + use<>> {
        let (prepared, question) = self.prepare_completion(user_id, completion).await?;
        self.stream(prepared, question, None).await
    }

    /// Asks something for another part of the hub, which keeps the answer itself.
    pub async fn stream_question(
        &self,
        user_id: &str,
        provider: ProviderName,
        feature_key: &str,
        question: Question,
    ) -> Result<impl Stream<Item = Result<ChatEvent>> + Send + use<>> {
        let prepared = Prepared {
            connection: self.usable_connection(user_id, provider).await?,
            usage: Usage {
                kind: Kind::Completion,
                details: details(json!({ "provider": provider, "model": question.model_id, "featureKey": feature_key })),
            },
        };
        self.stream(prepared, question, None).await
    }

    async fn prepare_message(&self, user_id: &str, session_id: &str, message: NewMessage) -> Result<(Prepared, Question, Exchange)> {
        let session = self.session(user_id, session_id).await?;
        let provider = session.provider.parse().map_err(|_| AppError::AiProviderNotFound)?;
        let prompt_ids = session.prompt_ids.map_or_default(|ids| ids.0);
        let (connection, preamble, history, images) = tokio::try_join!(
            self.usable_connection(user_id, provider),
            self.preamble(user_id, &prompt_ids),
            async { Ok(self.recent_messages(&session.id, HISTORY_LENGTH).await?) },
            self.images(user_id, &message.attachment_ids)
        )?;

        let Preamble { system, mut messages } = preamble;
        messages.extend(history);
        messages.push(ChatMessage {
            role: Role::User,
            content: message.content.clone(),
            images,
        });
        let model_id = message.model_id.unwrap_or(session.model_id);
        let prepared = Prepared {
            usage: Usage {
                kind: Kind::Chat,
                details: details(json!({
                    "provider": provider,
                    "model": model_id,
                    "featureKey": session.feature_key,
                    "sessionId": session.id,
                })),
            },
            connection,
        };
        let question = Question {
            model_id,
            system: join(system.into_iter().chain(message.context)),
            messages,
            max_tokens: message.max_tokens,
            temperature: message.temperature,
        };
        let exchange = Exchange {
            session_id: session.id,
            content: message.content,
            attachment_ids: message.attachment_ids,
        };
        Ok((prepared, question, exchange))
    }

    async fn prepare_completion(&self, user_id: &str, completion: NewCompletion) -> Result<(Prepared, Question)> {
        let (connection, preamble) = tokio::try_join!(
            self.usable_connection(user_id, completion.provider),
            self.preamble(user_id, &completion.prompt_ids)
        )?;
        let Preamble { mut system, mut messages } = preamble;
        for CompletionMessage { role, content } in completion.messages {
            if role == Role::System {
                system.push(content);
            } else {
                messages.push(ChatMessage {
                    role,
                    content,
                    images: Vec::new(),
                });
            }
        }
        let mut details = details(json!({ "provider": completion.provider, "model": completion.model_id }));
        if let Some(feature_key) = completion.feature_key {
            details.insert("featureKey".to_owned(), json!(feature_key));
        }
        let question = Question {
            model_id: completion.model_id,
            system: join(system),
            messages,
            max_tokens: completion.max_tokens,
            temperature: completion.temperature,
        };
        let usage = Usage {
            kind: Kind::Completion,
            details,
        };
        Ok((Prepared { connection, usage }, question))
    }

    async fn ask(&self, prepared: &Prepared, question: Question) -> Result<Completion> {
        let ask = async { self.open(&prepared.connection).await?.ask(question).await };
        match ask.await {
            Ok(completion) => Ok(completion),
            Err(error) => {
                self.record_failure(prepared, &error).await;
                Err(error)
            }
        }
    }

    async fn stream(
        &self,
        prepared: Prepared,
        question: Question,
        exchange: Option<Exchange>,
    ) -> Result<impl Stream<Item = Result<ChatEvent>> + Send + use<>> {
        let started_at = Instant::now();
        let open = async { self.open(&prepared.connection).await?.stream(question).await };
        let mut events = match open.await {
            Ok(events) => events,
            Err(error) => {
                self.record_failure(&prepared, &error).await;
                return Err(error);
            }
        };

        let ai = self.clone();
        Ok(try_stream! {
            let completion = loop {
                match events.try_next().await {
                    Ok(Some(StreamEvent::Delta(text))) => yield ChatEvent::Delta(text),
                    Ok(Some(StreamEvent::Done(completion))) => break completion,
                    Ok(None) => {
                        let error = failed("the stream ended without an answer");
                        ai.record_failure(&prepared, &error).await;
                        Err(error)?;
                    }
                    Err(error) => {
                        ai.record_failure(&prepared, &error).await;
                        Err(error)?;
                    }
                }
            };
            let mut answer = Answer::new(completion, started_at);
            if let Some(exchange) = &exchange {
                answer.id = Some(ai.store_exchange(exchange, &answer).await?);
            }
            ai.record_success(&prepared, &answer);
            yield ChatEvent::Done(answer);
        })
    }

    /// Stores a message with its answer and returns the id of the answer.
    /// It follows the id of the message, because rows inserted by one statement have consecutive ids.
    async fn store_exchange(&self, exchange: &Exchange, answer: &Answer) -> Result<u64> {
        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        // Rows of messages lock their session as well. If two answers did that first, neither could change it anymore.
        sqlx::query!(
            "UPDATE ai_sessions SET last_message_at = ?, updated_at = ? WHERE id = ?",
            now,
            now,
            exchange.session_id
        )
        .execute(&mut *transaction)
        .await?;
        let inserted = sqlx::query!(
            "
            INSERT INTO ai_messages (session_id, role, content, model_id, input_tokens, output_tokens, duration_ms)
            VALUES (?, 'user', ?, NULL, NULL, NULL, NULL), (?, 'assistant', ?, ?, ?, ?, ?)
            ",
            exchange.session_id,
            exchange.content,
            exchange.session_id,
            answer.content,
            answer.model_id,
            answer.input_tokens,
            answer.output_tokens,
            answer.duration_ms
        )
        .execute(&mut *transaction)
        .await?;
        let message_id = inserted.last_insert_id();
        if !exchange.attachment_ids.is_empty() {
            let mut query = QueryBuilder::new("UPDATE ai_attachments SET message_id = ");
            query.push_bind(message_id).push(" WHERE id IN ");
            push_list(&mut query, &exchange.attachment_ids);
            query.build().execute(&mut *transaction).await?;
        }
        transaction.commit().await?;
        Ok(message_id + 1)
    }

    fn record_success(&self, prepared: &Prepared, answer: &Answer) {
        let tokens = Tokens {
            input: answer.input_tokens.unwrap_or_default().into(),
            output: answer.output_tokens.unwrap_or_default().into(),
            cached_input: 0,
        };
        self.record_usage(&prepared.connection, tokens);
        let mut details = prepared.usage.details.clone();
        details.extend(self::details(json!({
            "model": answer.model_id,
            "inputTokens": answer.input_tokens,
            "outputTokens": answer.output_tokens,
            "durationMs": answer.duration_ms,
        })));
        let (code, _) = prepared.usage.kind.codes();
        self.record(code, Severity::Info, None, details);
    }

    async fn record_failure(&self, prepared: &Prepared, error: &AppError) {
        self.note_refusal(&prepared.connection, error).await;
        let (_, code) = prepared.usage.kind.codes();
        let description = error.report().description;
        self.record(code, Severity::Error, Some(description), prepared.usage.details.clone());
    }

    fn record(&self, code: &str, severity: Severity, description: Option<String>, details: Map<String, Value>) {
        self.logs.record_later(NewLogEvent {
            service: SERVICE.to_owned(),
            error_code: code.to_owned(),
            error_description: description,
            severity: severity as i16,
            category: Some("ai".to_owned()),
            source: Some("server".to_owned()),
            details: Some(details.into()),
            ..NewLogEvent::default()
        });
    }
}
