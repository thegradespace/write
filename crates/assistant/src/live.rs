//! The real services. Claude goes through Anthropic's own client; OpenAI through its chat
//! completions endpoint. Both block the calling thread, which is a background job in the app.

use crate::prompt::{Effort, Prompt};
use crate::{Error, Provider, Secret, Transport};

/// The Claude model. One place to change it.
pub const CLAUDE_MODEL: &str = "claude-opus-5-5";
/// The OpenAI model. One place to change it.
pub const OPENAI_MODEL: &str = "gpt-6.2-sol";
const OPENAI_URL: &str = "https://api.openai.com/v1/chat/completions";
/// Room for a long rewrite without running into the client's time limit for a single reply.
const MAX_TOKENS: i64 = 16000;

/// Sends requests to the service the key belongs to.
#[derive(Debug, Clone, Copy, Default)]
pub struct Live;

impl Transport for Live {
    fn send(&self, provider: Provider, key: &Secret, prompt: &Prompt) -> Result<String, Error> {
        match provider {
            Provider::Claude => claude(key, prompt),
            Provider::OpenAi => openai(key, prompt),
        }
    }
}

fn claude(key: &Secret, prompt: &Prompt) -> Result<String, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Error::Network(e.to_string()))?;
    runtime.block_on(claude_request(key, prompt))
}

async fn claude_request(key: &Secret, prompt: &Prompt) -> Result<String, Error> {
    use anthropic::types::beta::messages::{
        BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaStopReason, BetaThinkingConfigAdaptive, MessageCreateParams,
    };
    let client = anthropic::Client::new(key.expose()).map_err(|_| Error::Network(String::new()))?;
    let effort = match prompt.effort {
        Effort::Low => BetaEffortLevel::Low,
        Effort::Medium => BetaEffortLevel::Medium,
    };
    // If Claude Opus declines a request for safety reasons, the service may answer with another
    // Claude model instead of failing; that is what the fallbacks setting asks for.
    let params = MessageCreateParams::new(CLAUDE_MODEL, [BetaMessageParam::user(prompt.user.as_str())], MAX_TOKENS)
        .system(prompt.system.as_str())
        .thinking(BetaThinkingConfigAdaptive::new())
        .output_config(BetaOutputConfig::new().effort(effort))
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    let message = client.beta().messages().create(params).await.map_err(claude_error)?;
    match message.stop_reason {
        Some(BetaStopReason::Refusal) => Err(Error::Refused),
        Some(BetaStopReason::MaxTokens) => Err(Error::BadReply("the answer was cut off".to_owned())),
        _ => Ok(message.text()),
    }
}

fn claude_error(error: anthropic::CallError) -> Error {
    use anthropic::ApiErrorKind;
    match &error {
        anthropic::CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => Error::Unauthorised,
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded => Error::RateLimited,
            _ => Error::BadReply(String::new()),
        },
        _ => Error::Network(String::new()),
    }
}

fn openai(key: &Secret, prompt: &Prompt) -> Result<String, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(300)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(300)))
        .http_status_as_error(false)
        .build()
        .into();
    let body = serde_json::json!({
        "model": OPENAI_MODEL,
        "messages": [
            {"role": "system", "content": prompt.system},
            {"role": "user", "content": prompt.user},
        ],
    });
    let mut response = agent
        .post(OPENAI_URL)
        .header("Authorization", format!("Bearer {}", key.expose()))
        .send_json(&body)
        .map_err(|_| Error::Network(String::new()))?;
    let status = response.status().as_u16();
    if let Some(error) = openai_status(status) {
        return Err(error);
    }
    let value: serde_json::Value = response.body_mut().read_json().map_err(|_| Error::BadReply(String::new()))?;
    openai_text(&value)
}

/// The error an HTTP status means, or `None` for success.
pub(crate) fn openai_status(status: u16) -> Option<Error> {
    match status {
        200..=299 => None,
        401 | 403 => Some(Error::Unauthorised),
        429 => Some(Error::RateLimited),
        _ => Some(Error::BadReply(format!("status {status}"))),
    }
}

/// The reply text in a chat completion.
pub(crate) fn openai_text(value: &serde_json::Value) -> Result<String, Error> {
    let choice = value.pointer("/choices/0").ok_or_else(|| Error::BadReply("no choices".to_owned()))?;
    if choice.pointer("/message/refusal").and_then(serde_json::Value::as_str).is_some_and(|r| !r.is_empty()) {
        return Err(Error::Refused);
    }
    if choice.get("finish_reason").and_then(serde_json::Value::as_str) == Some("length") {
        return Err(Error::BadReply("the answer was cut off".to_owned()));
    }
    choice.pointer("/message/content").and_then(serde_json::Value::as_str).map(str::to_owned).ok_or_else(|| Error::BadReply("no text".to_owned()))
}
