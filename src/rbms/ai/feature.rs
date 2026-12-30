//! Runs a feature: what it knows goes to the service of the player, and what comes back is checked, stored and shown.

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Ai,
    credential::{Credential, failed, not_found},
    provider::{FailureKind, Provider, Question, Tokens},
    shape::Shape,
};
use crate::{
    error::error_number,
    javascript::json,
    rbms::{
        error::{Code, RbmsError, Result},
        new_id,
    },
    time::Timestamp,
};

/// What a run is called in the list of the work that is not finished.
const TASK: &str = "rbms ai feature";
const NO_MODEL: &str = "model_not_selected";
const NOT_ENOUGH_DATA: &str = "not_enough_data";

/// How deep the model should think. No service is told, because some models refuse that, but it is part of the hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
}

/// What a feature gets from a model, together with the form that the model is asked for. Both have the same names in the same order.
pub trait Output: Serialize + DeserializeOwned + Send + 'static {
    const SHAPE: Shape;
}

/// What stays the same in every run of a feature in one language.
#[derive(Clone, Debug)]
pub struct Feature {
    /// The name that answers are stored under.
    pub name: &'static str,
    /// Goes up when the numbers in the digest mean something else.
    pub analysis_version: i32,
    /// Goes up when the prompt changes.
    pub prompt_version: i32,
    pub system: String,
    pub schema_name: &'static str,
    pub max_output_tokens: u32,
    pub effort: Option<Effort>,
}

/// Whom an answer is for, and what it is about. A new answer about the same thing makes the pages forget the one before.
#[derive(Clone, Copy, Debug)]
pub struct Subject<'a> {
    pub account_id: &'a str,
    pub key: &'a str,
}

/// An answer as the pages show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Interpretation<T> {
    pub output: T,
    /// Whether no service was asked for it this time.
    pub cached: bool,
    /// Whether the same question would be asked today.
    pub is_current: bool,
    pub provider: Provider,
    pub model: String,
    pub usage: Tokens,
    pub created_at: i64,
}

struct StoredAnswer {
    input_hash: String,
    provider: String,
    model: String,
    output: Value,
    usage: Value,
    created_at: Timestamp,
}

/// An answer that was just given and has to be stored.
struct NewAnswer<'a> {
    feature: &'a Feature,
    account_id: &'a str,
    subject_key: &'a str,
    input_hash: &'a str,
    provider: Provider,
    model: &'a str,
    output: Value,
    tokens: Tokens,
}

impl Feature {
    /// Names everything that decides about an answer. The original server calculates the same, so its answers are found too.
    pub fn input_hash(&self, digest: &Value, provider: Provider, model: &str) -> String {
        let input = json!({
            "digest": digest,
            "system": self.system,
            "schemaName": self.schema_name,
            "analysisVersion": self.analysis_version,
            "promptVersion": self.prompt_version,
            "maxOutputTokens": self.max_output_tokens,
            "effort": self.effort,
            "provider": provider,
            "model": model,
        });
        hash_input(input)
    }
}

/// Names a value, whatever the order of the names in its objects is.
pub fn hash_input(value: Value) -> String {
    hex::encode(Sha256::digest(json::to_string(&json::sort_keys(value))))
}

/// What is missing before a model is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub need: &'static str,
}

impl Notice {
    pub const fn of(need: &'static str) -> Self {
        Self { need }
    }

    /// Refuses to ask a model as long as something is missing.
    pub fn refuse(notice: Option<Self>) -> Result<()> {
        notice.map_or(Ok(()), |Self { need }| Err(not_enough_data(need)))
    }
}

/// There are too few records to ask about. What is missing is only for the log.
pub fn not_enough_data(need: &str) -> RbmsError {
    RbmsError::from(Code::AiNotEnoughData).with_reason(NOT_ENOUGH_DATA).with_cause(need)
}

fn read_output<T: Output>(value: Value) -> Option<T> {
    serde_json::from_value(T::SHAPE.read(value)?).ok()
}

impl StoredAnswer {
    /// Older versions of the server may have stored something else, which is as good as nothing.
    fn into_interpretation<T: Output>(self, is_current: impl FnOnce(Provider, &str) -> bool) -> Option<Interpretation<T>> {
        let provider = self.provider.parse().ok()?;
        Some(Interpretation {
            output: read_output(self.output)?,
            cached: true,
            is_current: is_current(provider, &self.input_hash),
            provider,
            model: self.model,
            usage: serde_json::from_value(self.usage).unwrap_or_default(),
            created_at: self.created_at.millis(),
        })
    }
}

impl Ai {
    /// Asks a service, unless it has already answered the very same. This is what a `POST` does.
    ///
    /// The digest is all that the service learns, apart from the prompt. `refine` checks what the form cannot say, for example that
    /// every key is one of the digest, and may take out what is wrong. Without a result of it, nothing is stored.
    ///
    /// Once a service was asked, the run goes on to its end even if the player leaves, because the answer was paid for.
    pub async fn interpret<T: Output>(
        &self,
        feature: &Feature,
        subject: Subject<'_>,
        digest: &Value,
        refine: impl FnOnce(T) -> Option<T> + Send + 'static,
    ) -> Result<Interpretation<T>> {
        let Credential { provider, model, .. } = self.preferred_credential(subject.account_id).await?;
        let model = model.ok_or_else(|| RbmsError::invalid("model", NO_MODEL))?;
        let input_hash = feature.input_hash(digest, provider, &model);
        let known = self.answer_to(feature, subject, &input_hash).await?;
        if let Some(known) = known.and_then(|known| known.into_interpretation(|_, _| true)) {
            return Ok(known);
        }
        let limits = self.limits(subject.account_id).await?;
        let key = self.key(subject.account_id, provider).await?;

        let ai = self.clone();
        let feature = feature.clone();
        let (account_id, subject_key) = (subject.account_id.to_owned(), subject.key.to_owned());
        let input = json::to_string(digest);
        let run = async move {
            let hold = ai.reserve(&account_id, limits, Timestamp::now()).await?;
            let question = Question {
                model: &model,
                system: &feature.system,
                input: &input,
                schema_name: feature.schema_name,
                shape: &T::SHAPE,
                max_output_tokens: feature.max_output_tokens,
            };
            let answer = provider.ask(&ai.outbound, &key, &question).await;
            let counted = match answer.tokens {
                Some(tokens) => ai.count_tokens(&hold, tokens).await,
                None => Ok(()),
            };
            ai.release(&hold).await;
            counted?;
            let output = match answer.output {
                Ok(output) => output,
                Err(failure) => {
                    ai.note_refused_key(&account_id, provider, &failure).await?;
                    return Err(failed(provider, &failure));
                }
            };
            let output = read_output(output).and_then(refine).ok_or_else(|| {
                RbmsError::from(Code::AiOutputInvalid)
                    .with_reason(FailureKind::InvalidOutput.name())
                    .with_cause(format!("{} refused the answer", feature.name))
            })?;
            let tokens = answer.tokens.unwrap_or_default();
            let created_at = ai
                .store(NewAnswer {
                    feature: &feature,
                    account_id: &account_id,
                    subject_key: &subject_key,
                    input_hash: &input_hash,
                    provider,
                    model: &model,
                    output: serde_json::to_value(&output).map_err(|error| RbmsError::internal(error.to_string()))?,
                    tokens,
                })
                .await;
            Ok(Interpretation {
                output,
                cached: false,
                is_current: true,
                provider,
                model,
                usage: tokens,
                created_at: created_at.millis(),
            })
        };
        self.background.complete(TASK, run).await
    }

    /// The last answer about something, without asking anybody. This is what a `GET` shows, also when the answer is out of date.
    pub async fn last_interpretation<T: Output>(
        &self,
        feature: &Feature,
        subject: Subject<'_>,
        digest: &Value,
    ) -> Result<Option<Interpretation<T>>> {
        let answer = sqlx::query_as!(
            StoredAnswer,
            r#"SELECT input_hash, provider, model, output AS "output: Value", `usage` AS "usage: Value", created_at AS "created_at: Timestamp"
               FROM rbms_ai_result WHERE account_id = ? AND feature = ? AND subject_key = ? ORDER BY created_at DESC LIMIT 1"#,
            subject.account_id,
            feature.name,
            subject.key
        );
        let Some(answer) = answer.fetch_optional(&self.database).await? else {
            return Ok(None);
        };
        let model = answer.model.clone();
        Ok(answer.into_interpretation(|provider, hash| feature.input_hash(digest, provider, &model) == hash))
    }

    /// The key for the service that the player prefers, or else the oldest one.
    async fn preferred_credential(&self, account_id: &str) -> Result<Credential> {
        let credentials = self.credentials(account_id).await?;
        let preferred = self.user_setting(account_id).await?.default_provider;
        credentials
            .into_iter()
            .min_by_key(|credential| (Some(credential.provider) != preferred, credential.created_at))
            .ok_or_else(not_found)
    }

    async fn answer_to(&self, feature: &Feature, subject: Subject<'_>, input_hash: &str) -> Result<Option<StoredAnswer>> {
        let answer = sqlx::query_as!(
            StoredAnswer,
            r#"SELECT input_hash, provider, model, output AS "output: Value", `usage` AS "usage: Value", created_at AS "created_at: Timestamp"
               FROM rbms_ai_result WHERE account_id = ? AND feature = ? AND subject_key = ? AND input_hash = ?"#,
            subject.account_id,
            feature.name,
            subject.key,
            input_hash
        );
        Ok(answer.fetch_optional(&self.database).await?)
    }

    /// Stores an answer in place of an older one to the same question. If that fails, the player still gets to see it.
    async fn store(&self, answer: NewAnswer<'_>) -> Timestamp {
        let now = Timestamp::now();
        let stored = sqlx::query!(
            "INSERT INTO rbms_ai_result (id, account_id, feature, subject_key, input_hash, analysis_version, prompt_version, provider, model,
                                         output, `usage`, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE analysis_version = new.analysis_version, prompt_version = new.prompt_version, provider = new.provider,
                model = new.model, output = new.output, `usage` = new.`usage`, created_at = new.created_at",
            new_id("air_"),
            answer.account_id,
            answer.feature.name,
            answer.subject_key,
            answer.input_hash,
            answer.feature.analysis_version,
            answer.feature.prompt_version,
            answer.provider.name(),
            answer.model,
            answer.output,
            json!(answer.tokens),
            now
        );
        if let Err(error) = stored.execute(&self.database).await {
            let (feature, number) = (answer.feature.name, error_number(&error));
            tracing::error!(feature, number, "the answer of an AI service could not be stored");
        }
        now
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde::Deserialize;

    use super::*;
    use crate::{
        golden,
        rbms::{
            ai::testing::{AiServer, Reply},
            testing::read,
        },
    };

    const OWNER: &str = "rbms-user-owner";
    const SUBJECT: Subject<'_> = Subject {
        account_id: OWNER,
        key: "q:abc",
    };

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Note {
        title: String,
        keys: Vec<String>,
        weight: f64,
    }

    impl Output for Note {
        const SHAPE: Shape = Shape::Object(&[
            ("title", Shape::Line(20)),
            ("keys", Shape::List(&Shape::Text)),
            ("weight", Shape::Number),
        ]);
    }

    fn feature() -> Feature {
        Feature {
            name: "query",
            analysis_version: 1,
            prompt_version: 1,
            system: "system prompt".to_owned(),
            schema_name: "query_filters",
            max_output_tokens: 512,
            effort: Some(Effort::Low),
        }
    }

    fn digest() -> Value {
        json!({ "items": [{ "key": "seg.s1.bp", "value": 3.0 }] })
    }

    fn message(text: &str) -> Value {
        json!({
            "content": [{ "type": "text", "text": text }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 100, "output_tokens": 40, "cache_read_input_tokens": 20 },
        })
    }

    async fn run(server: &AiServer, digest: &Value) -> Result<Interpretation<Note>> {
        server.ai().interpret(&feature(), SUBJECT, digest, Some).await
    }

    async fn code_of(result: Result<Interpretation<Note>>) -> (String, Value) {
        let answer = read(result.unwrap_err()).await;
        (answer.code().to_owned(), answer.body["error"]["details"].clone())
    }

    async fn count(server: &AiServer, table: &str) -> i64 {
        let query = sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM rbms_ai_{table}"));
        sqlx::query_scalar(query).fetch_one(server.game.database()).await.unwrap()
    }

    #[test]
    fn names_questions_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-input-hash.json")) {
            let feature = Feature {
                system: "지시 \"문\"\n".to_owned(),
                schema_name: "name",
                prompt_version: 2,
                effort: input["effort"].as_str().map(|_| Effort::Low),
                ..feature()
            };
            let digest = serde_json::from_str(input["digest"].as_str().unwrap()).unwrap();
            let provider = input["target"]["provider"].as_str().unwrap().parse().unwrap();
            let hash = feature.input_hash(&digest, provider, input["target"]["model"].as_str().unwrap());
            assert_eq!(output, hash, "{input}");
        }
    }

    #[tokio::test]
    async fn asks_only_once_about_the_same() {
        let server = AiServer::start("rbms_ai_run").await;
        assert_eq!(code_of(run(&server, &digest()).await).await.0, "AI_CREDENTIAL_NOT_FOUND");
        server.register(OWNER, Provider::Anthropic, None).await;
        let (code, details) = code_of(run(&server, &digest()).await).await;
        assert_eq!(
            (code.as_str(), details),
            ("VALIDATION_ERROR", json!({ "field": "model", "reason": "model_not_selected" }))
        );
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        assert_eq!(
            server
                .ai()
                .last_interpretation::<Note>(&feature(), SUBJECT, &digest())
                .await
                .unwrap(),
            None
        );

        server
            .stand_in
            .reply_with(&message(r#"{"weight":2.0,"keys":["seg.s1.bp"],"title":" 트릴 약점 ","more":1}"#));
        let first = run(&server, &digest()).await.unwrap();
        let shown = json!({
            "output": { "title": "트릴 약점", "keys": ["seg.s1.bp"], "weight": 2.0 },
            "cached": false,
            "is_current": true,
            "provider": "anthropic",
            "model": "claude-test",
            "usage": { "inputTokens": 120, "outputTokens": 40, "cachedInputTokens": 20 },
            "created_at": first.created_at,
        });
        assert_eq!(json!(first), shown);
        let [request] = &server.stand_in.take_requests()[..] else {
            panic!("one request is enough");
        };
        assert!(
            request
                .body
                .as_ref()
                .unwrap()
                .contains(r#""content":"{\"items\":[{\"key\":\"seg.s1.bp\",\"value\":3}]}""#)
        );
        assert_eq!((count(&server, "result").await, count(&server, "inflight").await), (1, 0));

        let known = Interpretation { cached: true, ..first };
        assert_eq!(run(&server, &digest()).await.unwrap(), known);
        assert!(server.stand_in.take_requests().is_empty());
        let last = server.ai().last_interpretation(&feature(), SUBJECT, &digest()).await.unwrap();
        assert_eq!(last, Some(known));
        let other = json!({ "items": [] });
        let last: Option<Interpretation<Note>> = server.ai().last_interpretation(&feature(), SUBJECT, &other).await.unwrap();
        assert!(!last.unwrap().is_current);
        assert!(!run(&server, &other).await.unwrap().cached);
        let limits = server.ai().limits(OWNER).await.unwrap();
        let usage = json!(server.ai().usage(OWNER, limits, Timestamp::now()).await.unwrap());
        assert_eq!(
            usage["this_month"],
            json!({ "calls": 2, "input_tokens": 240, "output_tokens": 80, "cached_input_tokens": 40 })
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn counts_the_tokens_of_an_answer_with_half_a_character() {
        let server = AiServer::start("rbms_ai_half").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let body = message(r#"{"title":"HALF","keys":[],"weight":1}"#).to_string();
        for (half, digest) in [(r"\ud83d", json!(1)), (r"\\ud83d", json!(2))] {
            server.stand_in.reply(Reply {
                body: body.replace("HALF", half),
                ..Reply::default()
            });
            assert_eq!(run(&server, &digest).await.unwrap().output.title, "\u{fffd}", "{half}");
        }
        let limits = server.ai().limits(OWNER).await.unwrap();
        let usage = json!(server.ai().usage(OWNER, limits, Timestamp::now()).await.unwrap());
        assert_eq!(usage["this_month"]["output_tokens"], 80);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_no_failures() {
        let server = AiServer::start("rbms_ai_failure").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let good = r#"{"title":"t","keys":["missing"],"weight":1}"#;
        for (reply, refines, code) in [
            (
                message(r#"{"title":"longer than twenty characters","keys":[],"weight":1}"#),
                false,
                "AI_OUTPUT_INVALID",
            ),
            (message("no JSON"), false, "AI_OUTPUT_INVALID"),
            (message(good), true, "AI_OUTPUT_INVALID"),
            (json!({ "content": [], "stop_reason": "max_tokens" }), false, "AI_OUTPUT_TRUNCATED"),
            (json!({ "content": [], "stop_reason": "refusal" }), false, "AI_PROVIDER_REFUSED"),
        ] {
            server.stand_in.reply_with(&reply);
            let refine = move |note: Note| (!refines).then_some(note);
            let result = server.ai().interpret(&feature(), SUBJECT, &digest(), refine).await;
            assert_eq!(code_of(result).await.0, code, "{reply}");
        }
        assert_eq!((count(&server, "result").await, count(&server, "inflight").await), (0, 0));

        for (status, kind) in [(403, None), (401, Some(FailureKind::InvalidKey))] {
            server.stand_in.refuse(status, &json!({ "error": { "message": "no" } }));
            run(&server, &digest()).await.unwrap_err();
            let credentials = server.ai().credentials(OWNER).await.unwrap();
            assert_eq!(credentials[0].last_error_kind, kind, "{status}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_an_answer_that_cannot_be_stored() {
        let server = AiServer::start("rbms_ai_unstored").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let shrink = "ALTER TABLE rbms_ai_result MODIFY model varchar(1) NOT NULL";
        sqlx::raw_sql(shrink).execute(server.game.database()).await.unwrap();
        server.stand_in.reply_with(&message(r#"{"title":"t","keys":[],"weight":1}"#));
        assert_eq!(run(&server, &digest()).await.unwrap().output.title, "t");
        assert_eq!((count(&server, "result").await, count(&server, "inflight").await), (0, 0));
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_to_the_limits_of_the_player() {
        let server = AiServer::start("rbms_ai_limited").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let limits = crate::rbms::ai::OperatorLimits {
            daily_calls: 1,
            ..Default::default()
        };
        server.ai().set_operator_limits(limits, None).await.unwrap();
        server.stand_in.reply_with(&message(r#"{"title":"t","keys":[],"weight":1}"#));
        run(&server, &digest()).await.unwrap();
        server.stand_in.take_requests();
        let (code, details) = code_of(run(&server, &json!([])).await).await;
        assert_eq!((code.as_str(), details), ("AI_USAGE_LIMIT", json!({ "reason": "daily_calls" })));
        assert!(server.stand_in.take_requests().is_empty());
        // What is known costs nothing.
        assert!(run(&server, &digest()).await.unwrap().cached);
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_the_service_that_the_player_prefers() {
        let server = AiServer::start("rbms_ai_choice").await;
        server.register(OWNER, Provider::Ollama, Some("first")).await;
        let older = "UPDATE rbms_ai_credential SET created_at = '2026-01-01'";
        sqlx::raw_sql(older).execute(server.game.database()).await.unwrap();
        server.register(OWNER, Provider::Anthropic, Some("second")).await;
        for (preferred, model) in [
            (None, "first"),
            (Some(Provider::Anthropic), "second"),
            (Some(Provider::Openai), "first"),
        ] {
            let setting = crate::rbms::ai::UserSetting {
                default_provider: preferred,
                ..Default::default()
            };
            server.ai().set_user_setting(OWNER, setting).await.unwrap();
            let credential = server.ai().preferred_credential(OWNER).await.unwrap();
            assert_eq!(credential.model.as_deref(), Some(model), "{preferred:?}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn finishes_what_was_paid_for() {
        let server = AiServer::start("rbms_ai_left").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        server.stand_in.reply(Reply {
            body: message(r#"{"title":"t","keys":[],"weight":1}"#).to_string(),
            delay: Duration::from_millis(500),
            ..Reply::default()
        });
        let left = tokio::time::timeout(Duration::from_millis(300), run(&server, &digest())).await;
        assert!(left.is_err());
        server.game.server.settle().await;
        assert_eq!((count(&server, "result").await, count(&server, "inflight").await), (1, 0));
        assert!(run(&server, &digest()).await.unwrap().cached);
        server.stop().await;
    }

    #[tokio::test]
    async fn reads_answers_that_the_original_stored() {
        let server = AiServer::start("rbms_ai_stored").await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let hash = feature().input_hash(&digest(), Provider::Anthropic, "claude-test");
        let insert =
            "INSERT INTO rbms_ai_result (id, account_id, feature, subject_key, input_hash, provider, model, output, `usage`, created_at)
                      VALUES (?, 'rbms-user-owner', 'query', 'q:abc', ?, ?, 'claude-test', ?, ?, ?)";
        for (id, hash, provider, output, usage, created_at) in [
            (
                "1",
                hash.as_str(),
                "anthropic",
                r#"{"keys":[],"title":"t","weight":1}"#,
                r#"{"inputTokens":-1}"#,
                "2026-01-01",
            ),
            ("2", "2", "anthropic", r#"{"keys":[]}"#, "{}", "2026-01-02"),
            ("3", "3", "unknown", r#"{"keys":[],"title":"t","weight":1}"#, "{}", "2026-01-03"),
        ] {
            let insert = sqlx::query(insert)
                .bind(id)
                .bind(hash)
                .bind(provider)
                .bind(output)
                .bind(usage)
                .bind(created_at);
            insert.execute(server.game.database()).await.unwrap();
            let last = server
                .ai()
                .last_interpretation::<Note>(&feature(), SUBJECT, &digest())
                .await
                .unwrap();
            assert_eq!(
                last.map(|last| (last.is_current, last.usage)),
                (id == "1").then_some((true, Tokens::default())),
                "{id}"
            );
        }
        assert!(run(&server, &digest()).await.unwrap().cached);
        server.stop().await;
    }
}
