use std::sync::LazyLock;

use regex::Regex;
use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    ANSWER_TIMEOUT, Answer, CHECK_TIMEOUT, Failure, FailureKind, Model, Question, Tokens,
    http::{Reply, call, read_json, with_json},
};
use crate::{
    javascript::{json as javascript_json, number::deserialize_optional_integer, text},
    outbound::Outbound,
};

const URL: &str = "https://ollama.com/api";
/// Not every model there can be held to a form, so it is asked for in words.
const INSTRUCTION: &str = "Respond with exactly one JSON object that conforms to the JSON Schema below. Output only that JSON object, with no markdown fence and no commentary. Every property in the schema is required.";

static THOUGHTS: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s)<think>.*?</think>").expect("the expression is valid"));
static FENCES: LazyLock<Regex> = LazyLock::new(|| {
    let space = text::WHITESPACE;
    Regex::new(&format!("(?s)```(?i-u:json)?[{space}]*(.*?)```")).expect("the expression is valid")
});

#[derive(Deserialize)]
struct Chat {
    message: Message,
    done: bool,
    done_reason: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_integer")]
    prompt_eval_count: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_optional_integer")]
    prompt_eval_cached_count: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_optional_integer")]
    eval_count: Option<u64>,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ModelList {
    models: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    name: String,
}

fn request(outbound: &Outbound, method: Method, path: &str, key: &str) -> RequestBuilder {
    outbound.request_guarded(method, format!("{URL}{path}")).bearer_auth(key)
}

fn describe(reply: &Reply) -> Failure {
    reply.refusal(None, false)
}

pub async fn check_key(outbound: &Outbound, key: &str) -> Result<(), Failure> {
    let request = request(outbound, Method::GET, "/balance", key);
    call(request, CHECK_TIMEOUT, None, describe).await.map(drop)
}

pub async fn models(outbound: &Outbound, key: &str) -> Result<Vec<Model>, Failure> {
    let request = request(outbound, Method::GET, "/tags", key);
    let reply = call(request, CHECK_TIMEOUT, None, describe).await?;
    let list: ModelList = reply.read().ok_or_else(|| reply.failure(FailureKind::InvalidOutput))?;
    let models = list.models.into_iter().map(|model| Model {
        label: model.name.clone(),
        id: model.name,
        structured: None,
    });
    Ok(models.collect())
}

pub async fn ask(outbound: &Outbound, key: &str, question: &Question<'_>) -> Answer {
    let schema = javascript_json::to_string(&question.shape.schema());
    let body = json!({
        "model": question.model,
        "stream": false,
        "messages": [
            { "role": "system", "content": format!("{}\n\n{INSTRUCTION}\n\n{schema}", question.system) },
            { "role": "user", "content": question.input },
        ],
        "options": { "num_predict": question.max_output_tokens },
    });
    let request = with_json(request(outbound, Method::POST, "/chat", key), &body);
    let reply = match call(request, ANSWER_TIMEOUT, None, describe).await {
        Ok(reply) => reply,
        Err(failure) => return failure.into(),
    };
    let Some(chat) = reply.read::<Chat>() else {
        return reply.failure(FailureKind::InvalidOutput).into();
    };
    let tokens = Tokens {
        input: chat.prompt_eval_count.unwrap_or_default(),
        output: chat.eval_count.unwrap_or_default(),
        cached_input: chat.prompt_eval_cached_count.unwrap_or_default(),
    };
    if !chat.done {
        return reply.failed_answer(FailureKind::InvalidOutput, tokens);
    }
    if chat.done_reason.is_some_and(|reason| reason != "stop") {
        return reply.failed_answer(FailureKind::Truncated, tokens);
    }
    reply.answer(question.shape, parse_leniently(&chat.message.content.unwrap_or_default()), tokens)
}

/// Finds the JSON in an answer that may have more around it. All of the text is tried first, then what stands in code blocks, and then
/// everything between braces.
fn parse_leniently(text: &str) -> Option<Value> {
    let visible = THOUGHTS.replace_all(text, "");
    let visible = text::trim(&visible);
    let blocks = FENCES.captures_iter(visible).map(|block| text::trim(block.extract::<1>().1[0]));
    let mut candidates = [visible].into_iter().chain(blocks).chain(objects(visible));
    candidates.find_map(read_json)
}

/// Everything from an opening brace to the one that closes it, except for what lies in another object.
fn objects(text: &str) -> Vec<&str> {
    let mut objects = Vec::new();
    let (mut depth, mut start) = (0_usize, 0);
    let (mut is_in_string, mut is_escaped) = (false, false);
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            _ if is_escaped => is_escaped = false,
            b'\\' if is_in_string => is_escaped = true,
            b'"' => is_in_string = !is_in_string && depth > 0,
            _ if is_in_string => {}
            b'{' => {
                if depth == 0 {
                    start = index;
                }
                depth += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    objects.push(&text[start..=index]);
                }
            }
            _ => {}
        }
    }
    objects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn finds_json_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-lenient-json.json")) {
            let found = parse_leniently(input.as_str().unwrap());
            assert_eq!(
                output.as_str(),
                found.map(|value| javascript_json::to_string(&value)).as_deref(),
                "{input}"
            );
        }
    }
}
