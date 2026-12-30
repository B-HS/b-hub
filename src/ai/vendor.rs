use reqwest::{RequestBuilder, header::HeaderValue};

pub const OPENAI_URL: &str = "https://api.openai.com/v1";
pub const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
pub const OLLAMA_URL: &str = "https://ollama.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Gives a request for Anthropic its key, which stays out of the logs.
pub fn for_anthropic(request: RequestBuilder, key: &str) -> RequestBuilder {
    let request = request.header("anthropic-version", ANTHROPIC_VERSION);
    match HeaderValue::from_str(key) {
        Ok(mut key) => {
            key.set_sensitive(true);
            request.header("x-api-key", key)
        }
        // Sending this fails.
        Err(_) => request.header("x-api-key", key),
    }
}
