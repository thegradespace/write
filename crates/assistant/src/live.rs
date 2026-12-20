//! The real services. Claude goes through Anthropic's own client; OpenAI through its chat
//! completions endpoint. Both block the calling thread, which is a background job in the app.

use crate::prompt::{Effort, Prompt};
use crate::{Error, Provider, Secret, Transport};

/// The Claude model. One place to change it.
pub const CLAUDE_MODEL: &str = "claude-opus-5-5";
/// The OpenAI model. One place to change it. OpenAI's model selection guide, checked on
/// 2026-12-19, says "For most API workflows, start with GPT-6.2 Sol at medium reasoning effort",
/// and its model catalogue lists that model as `gpt-6.2-sol`
/// (<https://developers.openai.com/api/docs/guides/model-selection>,
/// <https://developers.openai.com/api/docs/models>).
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
            Provider::Claude => claude(key, prompt, &Options::default()).and_then(checked),
            Provider::OpenAi => openai(key, prompt),
        }
    }
}

/// How a Claude request is sent. The app always uses the default; the live check changes it to
/// provoke failures (an address that does not answer, a reply cut short).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Another address for the API, or `None` for Anthropic's own.
    pub base_url: Option<String>,
    pub max_tokens: i64,
    /// Retries after a lost connection or a busy service; `None` keeps the client's default.
    pub max_retries: Option<u32>,
}

impl Default for Options {
    fn default() -> Self {
        Self { base_url: None, max_tokens: MAX_TOKENS, max_retries: None }
    }
}

/// One answered Claude request: the reply and what it cost. Holds nothing of the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub text: String,
    /// The model that answered, which differs from [`CLAUDE_MODEL`] when the service fell back.
    pub model: String,
    /// `end_turn`, `max_tokens`, `refusal` and so on, or empty when the service gave none.
    pub stop_reason: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

impl Exchange {
    fn from_message(message: &anthropic::types::beta::messages::BetaMessage) -> Self {
        Self {
            text: message.text(),
            model: message.model.to_string(),
            stop_reason: message.stop_reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default(),
            input_tokens: message.usage.input_tokens,
            output_tokens: message.usage.output_tokens,
        }
    }
}

/// The reply's text, or the error its stop reason means.
pub fn checked(exchange: Exchange) -> Result<String, Error> {
    match exchange.stop_reason.as_str() {
        "refusal" => Err(Error::Refused),
        "max_tokens" | "model_context_window_exceeded" => Err(Error::CutOff),
        _ => Ok(exchange.text),
    }
}

/// Reads a Messages API reply as the client would, for tests with a canned reply.
pub fn exchange_from_json(json: &str) -> Result<Exchange, String> {
    let message: anthropic::types::beta::messages::BetaMessage = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(Exchange::from_message(&message))
}

/// Sends `prompt` to Claude and returns the answer, whatever its stop reason. [`checked`] turns
/// it into text or an error.
pub fn claude(key: &Secret, prompt: &Prompt, options: &Options) -> Result<Exchange, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Error::Network(e.to_string()))?;
    runtime.block_on(claude_request(key, prompt, options))
}

async fn claude_request(key: &Secret, prompt: &Prompt, options: &Options) -> Result<Exchange, Error> {
    use anthropic::types::beta::messages::{
        BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaThinkingConfigAdaptive, MessageCreateParams,
    };
    let mut builder = anthropic::Client::builder().api_key(key.expose());
    if let Some(url) = &options.base_url {
        builder = builder.base_url(url.as_str());
    }
    if let Some(retries) = options.max_retries {
        builder = builder.max_retries(retries);
    }
    let client = builder.build().map_err(|_| Error::Network(String::new()))?;
    let effort = match prompt.effort {
        Effort::Low => BetaEffortLevel::Low,
        Effort::Medium => BetaEffortLevel::Medium,
    };
    // If Claude Opus declines a request for safety reasons, the service may answer with another
    // Claude model instead of failing; that is what the fallbacks setting asks for.
    let params = MessageCreateParams::new(CLAUDE_MODEL, [BetaMessageParam::user(prompt.user.as_str())], options.max_tokens)
        .system(prompt.system.as_str())
        .thinking(BetaThinkingConfigAdaptive::new())
        .output_config(BetaOutputConfig::new().effort(effort))
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    let message = client.beta().messages().create(params).await.map_err(claude_error)?;
    Ok(Exchange::from_message(&message))
}

fn claude_error(error: anthropic::CallError) -> Error {
    use anthropic::ApiErrorKind;
    match &error {
        anthropic::CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => Error::Unauthorised,
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded => Error::RateLimited,
            _ => Error::BadReply(String::new()),
        },
        anthropic::CallError::Decode(_) => Error::BadReply(String::new()),
        _ => Error::Network(String::new()),
    }
}

fn openai(key: &Secret, prompt: &Prompt) -> Result<String, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(300)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(300)))
        .http_status_as_error(false)
        // The operating system's own certificate store: ureq is built without bundled roots, and
        // without this setting it refuses to connect at all.
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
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
        return Err(Error::CutOff);
    }
    choice.pointer("/message/content").and_then(serde_json::Value::as_str).map(str::to_owned).ok_or_else(|| Error::BadReply("no text".to_owned()))
}

#[cfg(test)]
mod network {
    use super::*;

    /// Reaches OpenAI over TLS with a made-up key: the answer must be the service refusing the
    /// key, not a failure to connect. Free; needs the network, so it is ignored by default.
    #[test]
    #[ignore = "needs the network"]
    fn openai_is_reached_over_tls() {
        let prompt = Prompt { system: String::new(), user: "hi".into(), effort: Effort::Low };
        assert_eq!(openai(&Secret::new("sk-not-a-real-key-000000000000"), &prompt), Err(Error::Unauthorised));
    }
}
