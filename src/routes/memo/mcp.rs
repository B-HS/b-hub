//! Lets AI applications that have no shell find and write memos, as the Model Context Protocol says.
//!
//! Nothing is kept between requests. Every one of them has the token of the user, and gets one JSON object as its answer. Applications
//! that begin with `initialize`, as before 2026-07-28, are understood as well.

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{
    access::{Action, Permission, Resource},
    error::{AppError, Result},
    extract::{JsonBytes, Requester, parse_json},
    memo::{Memo, NewText, Operation, TextChanges},
};

/// The version without a handshake.
const MODERN: &str = "2026-07-28";
/// Those that begin with `initialize`, the latest first.
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

const INVALID_JSON: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const HEADER_MISMATCH: i32 = -32020;
const UNSUPPORTED_VERSION: i32 = -32022;

/// How long applications may keep the list of tools, which only changes with the hub.
const FRESH_MS: u32 = 3_600_000;
/// How much of a text is answered at once. Applications have little room for each answer.
const TEXT_CHARS: usize = 40_000;

const INSTRUCTIONS: &str = include_str!("mcp/instructions.md");
const TOOLS: &str = include_str!("mcp/tools.json");

/// What pages have for screens and for keeping copies of them, which says nothing about their content.
const UNSAID: [&str; 19] = [
    "seq",
    "position",
    "revision",
    "documentRevision",
    "digest",
    "style",
    "cover",
    "icon",
    "favoritePosition",
    "visitedAt",
    "notify",
    "trashRootId",
    // Where the user was is nothing for the AI that asks.
    "origin",
    "encryption",
    "systemName",
    "expiresAt",
    "layout",
    "color",
    "publication",
];

/// A message of JSON-RPC.
#[derive(Debug, Deserialize)]
struct Message {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Map<String, Value>,
}

/// Why a message cannot be answered as it asks.
#[derive(Debug)]
struct Refusal {
    status: StatusCode,
    code: i32,
    message: String,
    data: Option<Value>,
}

/// Something that applications can do, as they are told of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    name: String,
    title: String,
    description: String,
    input_schema: Value,
    annotations: Value,
    #[serde(skip_serializing, default)]
    permission: Effect,
}

/// What a tool does to the memos of the user, which their token has to allow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Effect {
    #[default]
    Read,
    Write,
    Delete,
}

/// A tool that is about one page. What else it takes is for the hub.
#[derive(Debug, Deserialize, Validate)]
struct About {
    #[garde(skip)]
    id: Uuid,
}

#[derive(Debug, Deserialize, Validate)]
struct Reading {
    #[garde(skip)]
    id: Uuid,
    /// How many characters of the text to leave out.
    #[garde(skip)]
    #[serde(default)]
    offset: usize,
}

impl Effect {
    fn permission(self) -> Permission {
        let action = match self {
            Self::Read => Action::Read,
            Self::Write => Action::Write,
            Self::Delete => Action::Delete,
        };
        Permission::own(Resource::Memo, action)
    }
}

impl Refusal {
    fn new(status: StatusCode, code: i32, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            data: None,
        }
    }

    fn bad(code: i32, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    fn unsupported(requested: &str) -> Self {
        let supported: Vec<_> = std::iter::once(MODERN).chain(LEGACY).collect();
        Self {
            data: Some(json!({ "supported": supported, "requested": requested })),
            ..Self::bad(UNSUPPORTED_VERSION, "Unsupported protocol version")
        }
    }

    fn answer(self, id: Option<&Value>) -> Response {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = self.data {
            error["data"] = data;
        }
        let body = json!({ "jsonrpc": "2.0", "id": id, "error": error });
        (self.status, axum::Json(body)).into_response()
    }
}

/// There is no stream of its own to listen to.
pub async fn listen(_: Requester) -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

pub async fn answer(requester: Requester, State(memo): State<Memo>, headers: HeaderMap, JsonBytes(body): JsonBytes) -> Result<Response> {
    let message: Message = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(error) if error.is_data() => return Ok(Refusal::bad(INVALID_REQUEST, "Invalid request").answer(None)),
        Err(_) => return Ok(Refusal::bad(INVALID_JSON, "Parse error").answer(None)),
    };
    // Notifications and answers want nothing back.
    let (Some(id), Some(method)) = (&message.id, &message.method) else {
        return Ok(StatusCode::ACCEPTED.into_response());
    };
    let is_modern = match check(&headers, method, &message.params) {
        Ok(is_modern) => is_modern,
        Err(refusal) => return Ok(refusal.answer(Some(id))),
    };
    match carry_out(&requester, &memo, method, &message.params, is_modern).await? {
        Ok(mut result) => {
            if is_modern {
                result["resultType"] = json!("complete");
                result["_meta"] = json!({ SERVER: server() });
            }
            Ok(axum::Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response())
        }
        Err(refusal) => Ok(refusal.answer(Some(id))),
    }
}

/// Makes sure that the headers say the same as the message, for whoever stands in between and only reads them. Returns whether the
/// application uses the version without a handshake.
fn check(headers: &HeaderMap, method: &str, params: &Map<String, Value>) -> std::result::Result<bool, Refusal> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let named = header("mcp-protocol-version");
    let version = params.get("_meta").and_then(|meta| meta.get(VERSION)).and_then(Value::as_str);
    let Some(version) = version else {
        return match named {
            Some(MODERN) => Err(Refusal::bad(
                HEADER_MISMATCH,
                format!("Header mismatch: the message has no {VERSION}"),
            )),
            Some(named) if !LEGACY.contains(&named) => Err(Refusal::unsupported(named)),
            _ => Ok(false),
        };
    };
    let expect = |name: &str, given: Option<&str>, wanted: &str| {
        if given == Some(wanted) {
            Ok(())
        } else {
            Err(Refusal::bad(
                HEADER_MISMATCH,
                format!("Header mismatch: {name} does not match the message"),
            ))
        }
    };
    expect("MCP-Protocol-Version", named, version)?;
    if version != MODERN {
        return Err(Refusal::unsupported(version));
    }
    expect("Mcp-Method", header("mcp-method"), method)?;
    if method == "tools/call" {
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
        let given = header("mcp-name").and_then(decoded);
        expect("Mcp-Name", given.as_deref(), name)?;
    }
    Ok(true)
}

/// Reads the value of a header that may have been written in base64, because headers only take plain letters.
fn decoded(value: &str) -> Option<String> {
    let Some(encoded) = value.strip_prefix("=?base64?").and_then(|rest| rest.strip_suffix("?=")) else {
        return Some(value.to_owned());
    };
    String::from_utf8(BASE64_STANDARD.decode(encoded).ok()?).ok()
}

fn server() -> Value {
    json!({ "name": "b-hub-memo", "title": "b-hub 메모", "version": env!("CARGO_PKG_VERSION") })
}

/// The tools that the token of an application is enough for.
fn tools(requester: &Requester) -> Vec<Tool> {
    let tools: Vec<Tool> = serde_json::from_str(TOOLS).expect("the tools are written by hand and tested");
    let is_open = |tool: &Tool| requester.require(tool.permission.permission()).is_ok();
    tools.into_iter().filter(is_open).collect()
}

async fn carry_out(
    requester: &Requester,
    memo: &Memo,
    method: &str,
    params: &Map<String, Value>,
    is_modern: bool,
) -> Result<std::result::Result<Value, Refusal>> {
    let capabilities = json!({ "tools": {} });
    Ok(Ok(match method {
        "server/discover" if is_modern => {
            let versions: Vec<_> = std::iter::once(MODERN).chain(LEGACY).collect();
            json!({
                "supportedVersions": versions, "capabilities": capabilities, "instructions": INSTRUCTIONS,
                "ttlMs": FRESH_MS, "cacheScope": "public",
            })
        }
        "initialize" if !is_modern => {
            let wanted = params.get("protocolVersion").and_then(Value::as_str);
            let version = LEGACY.into_iter().find(|version| Some(*version) == wanted).unwrap_or(LEGACY[0]);
            json!({ "protocolVersion": version, "capabilities": capabilities, "serverInfo": server(), "instructions": INSTRUCTIONS })
        }
        "ping" if !is_modern => json!({}),
        "tools/list" => {
            let mut list = json!({ "tools": tools(requester) });
            if is_modern {
                list["ttlMs"] = json!(FRESH_MS);
                list["cacheScope"] = json!("private");
            }
            list
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let Some(tool) = tools(requester).into_iter().find(|tool| tool.name == name) else {
                return Ok(Err(Refusal::new(StatusCode::OK, INVALID_PARAMS, format!("Unknown tool: {name}"))));
            };
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match use_tool(memo, &requester.user.id, &tool.name, &arguments).await {
                Ok(texts) => {
                    let content: Vec<_> = texts.into_iter().map(|text| json!({ "type": "text", "text": text })).collect();
                    json!({ "content": content, "isError": false })
                }
                Err(error) if !error.is_lasting() => return Err(error),
                // The AI can read what is wrong, and try again.
                Err(error) => {
                    json!({ "content": [{ "type": "text", "text": tidy(error.describe()).to_string() }], "isError": true })
                }
            }
        }
        _ => {
            let status = if is_modern { StatusCode::NOT_FOUND } else { StatusCode::OK };
            return Ok(Err(Refusal::new(status, UNKNOWN_METHOD, format!("Method not found: {method}"))));
        }
    }))
}

/// Reads what a tool is given as the body of the address that does the same.
fn read<T: DeserializeOwned + Validate<Context = ()>>(arguments: &Value) -> Result<T> {
    parse_json(arguments.to_string().as_bytes())
}

/// Does what a tool is for, and returns what there is to say about it.
async fn use_tool(memo: &Memo, user_id: &str, name: &str, arguments: &Value) -> Result<Vec<String>> {
    let about = || read::<About>(arguments).map(|About { id }| id);
    let change = async |operation| shown(&memo.change(user_id, operation).await?);
    let answer = match name {
        "search_memos" => shown(&memo.search(user_id, read(arguments)?).await?)?,
        "find_passages" => shown(&memo.passages(user_id, read(arguments)?).await?)?,
        "list_memos" => shown(&memo.list(user_id, read(arguments)?).await?)?,
        "list_tags" => shown(&memo.tags(user_id).await?)?,
        "read_memo" => return read_memo(memo, user_id, &read(arguments)?).await,
        "read_database" => shown(&memo.database(user_id, about()?).await?)?,
        "query_rows" => shown(&memo.rows(user_id, about()?, read(arguments)?).await?)?,
        "create_memo" => shown(&memo.create(user_id, read(arguments)?).await?)?,
        "write_quick_note" => shown(&memo.write_quick_note(user_id, read(arguments)?).await?)?,
        "append_to_memo" | "replace_in_memo" => {
            let changes: TextChanges = if name == "append_to_memo" {
                read(&json!({ "append": arguments["markdown"] }))?
            } else {
                read(&json!({ "replace": arguments }))?
            };
            shown(&memo.change_markdown(user_id, about()?, changes).await?)?
        }
        "rewrite_memo" => {
            let new: NewText = read(&json!({ "markdown": arguments["markdown"] }))?;
            shown(&memo.replace_markdown(user_id, about()?, new).await?)?
        }
        "update_memo" => {
            let changes = read(arguments)?;
            change(Operation::Update {
                page_id: about()?,
                changes,
            })
            .await?
        }
        "move_memo" => {
            let destination = read(arguments)?;
            change(Operation::Move {
                page_id: about()?,
                destination,
            })
            .await?
        }
        "set_values" => {
            let values = serde_json::from_value(arguments["values"].clone()).map_err(|error| AppError::invalid(error.to_string()))?;
            shown(&memo.change_values(user_id, about()?, values).await?)?
        }
        "trash_memo" => change(Operation::Trash { page_id: about()? }).await?,
        "restore_memo" => change(Operation::Restore { page_id: about()? }).await?,
        _ => return Err(AppError::invalid(format!("the tool {name} does nothing"))),
    };
    Ok(vec![answer])
}

/// Reads a page and its text. Folders have none, and only the devices of the user can read locked ones.
async fn read_memo(memo: &Memo, user_id: &str, reading: &Reading) -> Result<Vec<String>> {
    let page = to_json(&memo.page(user_id, reading.id).await?)?;
    let has_text = page["kind"] == "page" && page["encryption"].is_null();
    let about = tidy(page).to_string();
    if !has_text {
        return Ok(vec![about]);
    }
    let text = memo.markdown(user_id, reading.id).await?;
    let part: String = text.chars().skip(reading.offset).take(TEXT_CHARS).collect();
    let end = reading.offset + part.chars().count();
    let rest = text.chars().count().saturating_sub(end);
    let mut texts = vec![about, part];
    if rest > 0 {
        texts.push(format!("뒤에 {rest}자가 더 있습니다. offset 을 {end} 로 다시 읽으세요."));
    }
    Ok(texts)
}

fn to_json(value: &impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| AppError::InternalError(error.into()))
}

fn shown(value: &impl Serialize) -> Result<String> {
    to_json(value).map(|value| tidy(value).to_string())
}

/// Leaves out what is empty or only for screens, because AI pays for every word.
fn tidy(value: Value) -> Value {
    let is_empty = |value: &Value| match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    };
    match value {
        Value::Array(items) => items.into_iter().map(tidy).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter().filter(|(name, _)| !UNSAID.contains(&&**name));
            let fields = fields.map(|(name, value)| (name, tidy(value)));
            fields.filter(|(name, value)| name == "items" || !is_empty(value)).collect()
        }
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE},
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        routes::memo::{
            databases::tests::{add, create_database, name},
            tests::{create, id, read, start},
        },
        testing::{Actor, Answer, TestServer},
    };

    const ADDRESS: &str = "/api/memo/mcp";

    struct Client<'a> {
        server: &'a TestServer,
        token: String,
    }

    impl<'a> Client<'a> {
        async fn new(server: &'a TestServer, permissions: &[&str]) -> Self {
            let body = json!({ "name": "비서", "permissions": permissions }).to_string();
            let headers = HeaderMap::from_iter([(CONTENT_TYPE, HeaderValue::from_static("application/json"))]);
            let issued = server
                .request_with(Method::POST, Actor::User, "/api/auth/token", headers, body.into_bytes())
                .await;
            let token = issued.body["data"]["token"].as_str().unwrap().to_owned();
            Self { server, token }
        }

        async fn send(&self, method: Method, headers: &[(&'static str, &str)], body: &Value) -> Answer {
            let mut all = HeaderMap::from_iter([
                (CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (AUTHORIZATION, format!("Bearer {}", self.token).parse().unwrap()),
            ]);
            all.extend(
                headers
                    .iter()
                    .map(|(name, value)| (HeaderName::from_static(name), value.parse().unwrap())),
            );
            self.server
                .request_with(method, Actor::Nobody, ADDRESS, all, body.to_string().into_bytes())
                .await
        }

        /// Asks as applications do that know the version without a handshake.
        async fn ask(&self, method: &str, mut params: Value) -> Answer {
            params["_meta"] = json!({ VERSION: MODERN });
            let named = params["name"].as_str().unwrap_or_default().to_owned();
            let headers = [("mcp-protocol-version", MODERN), ("mcp-method", method), ("mcp-name", &named)];
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
            self.send(Method::POST, &headers, &body).await
        }

        async fn call(&self, tool: &str, arguments: Value) -> (bool, Vec<String>) {
            let answer = self.ask("tools/call", json!({ "name": tool, "arguments": arguments })).await;
            assert_eq!(answer.status, StatusCode::OK, "{tool}: {}", answer.body);
            let result = &answer.body["result"];
            let content = result["content"].as_array().unwrap_or_else(|| panic!("{tool}: {}", answer.body));
            let texts = content.iter().map(|part| part["text"].as_str().unwrap().to_owned()).collect();
            (result["isError"] == false, texts)
        }

        async fn done(&self, tool: &str, arguments: Value) -> Value {
            let (is_done, texts) = self.call(tool, arguments).await;
            assert!(is_done, "{tool}: {texts:?}");
            serde_json::from_str(&texts[0]).unwrap()
        }
    }

    #[test]
    fn describes_its_tools() {
        let tools: Vec<Tool> = serde_json::from_str(TOOLS).unwrap();
        for tool in &tools {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            let properties = &tool.input_schema["properties"];
            let required = tool.input_schema["required"].as_array().into_iter().flatten();
            assert!(
                required.into_iter().all(|name| properties[name.as_str().unwrap()].is_object()),
                "{}",
                tool.name
            );
            assert_eq!(tool.annotations["readOnlyHint"], tool.permission == Effect::Read, "{}", tool.name);
        }
    }

    #[test]
    fn reads_headers_that_were_encoded() {
        assert_eq!(decoded("search_memos").as_deref(), Some("search_memos"));
        assert_eq!(decoded("=?base64?6rCA?=").as_deref(), Some("가"));
        assert_eq!(decoded("=?base64?!?="), None);
    }

    #[tokio::test]
    async fn lets_applications_find_and_write() {
        let server = start("memo_mcp").await;
        let client = Client::new(&server, &["own:memo:read", "own:memo:write", "own:memo:delete"]).await;
        let found = client.ask("server/discover", json!({})).await;
        assert_eq!(found.body["result"]["supportedVersions"][0], MODERN);
        assert_eq!(found.body["result"]["resultType"], "complete");
        let tools = client.ask("tools/list", json!({})).await;
        let tools = tools.body["result"]["tools"].as_array().unwrap().clone();
        assert!(tools.iter().any(|tool| tool["name"] == "trash_memo") && tools.iter().all(|tool| tool["permission"].is_null()));

        let made = client
            .done("create_memo", json!({ "title": "장보기", "markdown": "- [ ] 우유\n- [ ] 달걀" }))
            .await;
        let page = made["id"].as_str().unwrap();
        client.done("append_to_memo", json!({ "id": page, "markdown": "- [ ] 빵" })).await;
        client
            .done("replace_in_memo", json!({ "id": page, "find": "달걀", "with": "두부" }))
            .await;
        let (_, texts) = client.call("read_memo", json!({ "id": page })).await;
        assert!(
            texts[1].contains("우유") && texts[1].contains("두부") && texts[1].contains("빵"),
            "{texts:?}"
        );
        assert!(!texts[0].contains("null") && !texts[0].contains("\"seq\""), "{}", texts[0]);
        client
            .done("update_memo", json!({ "id": page, "title": "주말 장보기", "isPinned": true }))
            .await;
        let found = client.done("search_memos", json!({ "text": "주말" })).await;
        assert_eq!(found["items"][0]["id"], page);
        client.done("rewrite_memo", json!({ "id": page, "markdown": "다 샀다" })).await;
        let (_, texts) = client.call("read_memo", json!({ "id": page, "offset": 2 })).await;
        assert_eq!(texts[1].trim(), "샀다");
        let history = read(&server, &format!("/pages/{page}/history")).await;
        assert!(history.to_string().contains("비서"), "{history}");

        let folder = client.done("create_memo", json!({ "title": "집", "kind": "folder" })).await;
        let moved = client.done("move_memo", json!({ "id": page, "parentId": folder["id"] })).await;
        assert_eq!(moved["parentId"], folder["id"]);
        let list = client.done("list_memos", json!({ "parentId": folder["id"] })).await;
        assert_eq!(list["items"].as_array().unwrap().len(), 1);
        client.done("trash_memo", json!({ "id": page })).await;
        assert_eq!(
            client.done("list_memos", json!({ "parentId": folder["id"] })).await["items"],
            json!([])
        );
        client.done("restore_memo", json!({ "id": page })).await;
        client.done("write_quick_note", json!({ "text": "전화하기 #할일" })).await;
        client.done("list_tags", json!({})).await;
        client.done("find_passages", json!({ "query": "전화" })).await;

        // Mistakes are for the AI to read.
        let (is_done, texts) = client.call("read_memo", json!({ "id": id() })).await;
        assert!(!is_done && texts[0].contains("MEMO_PAGE_NOT_FOUND"), "{texts:?}");
        let (is_done, texts) = client.call("read_memo", json!({ "id": "장보기" })).await;
        assert!(!is_done && texts[0].contains("VALIDATION_ERROR"), "{texts:?}");
    }

    #[tokio::test]
    async fn lets_applications_use_databases() {
        let server = start("memo_mcp_rows").await;
        let client = Client::new(&server, &["own:memo:read", "own:memo:write"]).await;
        let (database, source) = create_database(&server, "할 일").await;
        let cost = add(&server, &source, json!({ "name": "값", "type": "number" })).await;
        let known = client.done("read_database", json!({ "id": database })).await;
        assert_eq!(known["sources"][0]["id"], source);
        let row = client
            .done(
                "create_memo",
                json!({ "title": "표 사기", "sourceId": source, "values": { name(&cost): { "number": 3 } } }),
            )
            .await;
        let changed = client
            .done("set_values", json!({ "id": row["id"], "values": { name(&cost): { "number": 5 } } }))
            .await;
        assert_eq!(changed["values"][name(&cost)]["number"], 5.0);
        let conditions = json!([{ "propertyId": name(&cost), "operator": ">", "value": 4 }]);
        let query = json!({ "id": source, "filter": { "match": "all", "conditions": conditions } });
        let rows = client.done("query_rows", query).await;
        assert_eq!(rows["items"][0]["title"], "표 사기");
    }

    #[tokio::test]
    async fn speaks_with_older_applications() {
        let server = start("memo_mcp_legacy").await;
        let page = create(&server, json!({ "title": "읽기만" })).await;
        let client = Client::new(&server, &["own:memo:read"]).await;
        let post = async |headers: &[(&'static str, &str)], body: Value| client.send(Method::POST, headers, &body).await;
        let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } });
        let hello = post(&[], hello).await;
        assert_eq!(hello.body["result"]["protocolVersion"], "2025-06-18");
        assert!(hello.body["result"]["resultType"].is_null());
        let ready = post(&[], json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
        assert_eq!(ready.status, StatusCode::ACCEPTED);
        assert_eq!(
            client.send(Method::GET, &[], &json!({})).await.status,
            StatusCode::METHOD_NOT_ALLOWED
        );
        let version = [("mcp-protocol-version", "2025-06-18")];
        let list = post(&version, json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list" })).await;
        let names: Vec<_> = list.body["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| &tool["name"])
            .collect();
        assert!(
            names.contains(&&json!("read_memo")) && !names.contains(&&json!("create_memo")),
            "{names:?}"
        );

        // A token that only reads does not write.
        let trash = json!({ "name": "trash_memo", "arguments": { "id": page } });
        let trash = post(
            &version,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": trash }),
        )
        .await;
        assert_eq!(trash.body["error"]["code"], INVALID_PARAMS);

        let code = |answer: &Answer| (answer.status.as_u16(), answer.body["error"]["code"].as_i64().unwrap_or_default());
        let list = |params: Value| json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": params });
        let unknown = post(&[("mcp-protocol-version", "1900-01-01")], list(json!({}))).await;
        assert_eq!(code(&unknown), (400, UNSUPPORTED_VERSION.into()));
        let modern = json!({ "_meta": { VERSION: MODERN } });
        let headers = [("mcp-protocol-version", MODERN), ("mcp-method", "tools/call")];
        assert_eq!(code(&post(&headers, list(modern.clone())).await), (400, HEADER_MISMATCH.into()));
        assert_eq!(code(&post(&[], list(modern)).await), (400, HEADER_MISMATCH.into()));
        assert_eq!(code(&client.ask("resources/list", json!({})).await), (404, UNKNOWN_METHOD.into()));
        assert_eq!(code(&post(&[], json!([])).await), (400, INVALID_REQUEST.into()));
    }
}
