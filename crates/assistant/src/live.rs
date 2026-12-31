//! Claude, through Anthropic's own client. Blocks the calling thread, which is a background job.

use anthropic::types::beta::messages::{
    BetaBase64ImageSourceMediaType, BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaJsonOutputFormat, BetaMessageParam,
    BetaOutputConfig, BetaThinkingConfigAdaptive, MessageCreateParams,
};

use crate::{Error, Prompt, Secret, Still, Transport};

/// The Claude model. One place to change it.
pub const CLAUDE_MODEL: &str = "claude-opus-5-6";
/// Room for thinking and a long list of cuts, within the client's limit for a reply in one piece.
const MAX_TOKENS: i64 = 16_000;

/// Sends requests to Claude.
#[derive(Debug, Clone, Copy, Default)]
pub struct Live;

impl Transport for Live {
    fn send(&self, key: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<String, Error> {
        self.measured(key, prompt, stills).map(|(text, _)| text)
    }
}

impl Live {
    /// The reply, and how many tokens Claude wrote for it, thinking included.
    pub fn measured(&self, key: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<(String, i64), Error> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| Error::Network)?;
        runtime.block_on(request(key, prompt, stills))
    }
}

async fn request(key: &Secret, prompt: &Prompt, stills: &[Still]) -> Result<(String, i64), Error> {
    let client = anthropic::Client::builder().api_key(key.expose()).build().map_err(|_| Error::Network)?;
    let mut content: Vec<BetaContentBlockParam> = vec![BetaContentBlockParam::text(prompt.film.as_str())];
    for still in stills {
        content.push(BetaContentBlockParam::text(crate::prompt::still_name(still)));
        content.push(BetaImageBlockParam::from_bytes(still.jpeg.clone(), BetaBase64ImageSourceMediaType::Jpeg).into());
    }
    content.push(BetaContentBlockParam::text(prompt.request.as_str()));
    let format = BetaJsonOutputFormat::new(prompt.form.schema());
    let params = MessageCreateParams::new(CLAUDE_MODEL, [BetaMessageParam::user(content)], MAX_TOKENS)
        .system(prompt.system.as_str())
        .thinking(BetaThinkingConfigAdaptive::new())
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium).format(format))
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    let message = client.beta().messages().create(params).await.map_err(|e| failure(&e))?;
    match message.stop_reason.as_ref().map(|r| r.as_str()) {
        Some("refusal") => Err(Error::Refused),
        Some("max_tokens" | "model_context_window_exceeded") => Err(Error::CutOff),
        // the reply does not follow the schema and must not be used
        Some("schema_enforcement_failed") => Err(Error::BadReply("schema".into())),
        _ => Ok((message.text(), message.usage.output_tokens)),
    }
}

fn failure(error: &anthropic::CallError) -> Error {
    use anthropic::ApiErrorKind;
    match error {
        anthropic::CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => Error::Unauthorised,
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded => Error::RateLimited,
            kind => Error::BadReply(format!("{kind:?}")),
        },
        anthropic::CallError::Decode(_) => Error::BadReply("decode".into()),
        _ => Error::Network,
    }
}
