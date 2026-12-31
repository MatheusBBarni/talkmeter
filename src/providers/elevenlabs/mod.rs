//! Client of the ElevenLabs API.
//!
//! Written from the documentation and tested against a local server that
//! answers what the documentation shows. See
//! [speech-to-text](https://elevenlabs.io/docs/api-reference/speech-to-text/convert),
//! [errors](https://elevenlabs.io/docs/eleven-api/resources/errors) and
//! [subscription](https://elevenlabs.io/docs/api-reference/user/subscription/get).

mod progress;

use std::time::Duration;

use futures::FutureExt;
use futures::future::BoxFuture;
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest::multipart::{Form, Part};
use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect, retry};
use serde::Deserialize;

use self::progress::Progress;
use super::{
    ApiKey, KeyCheck, ProviderError, ProviderId, TranscribeOptions, Transcriber, Transcript,
};
use crate::core::audio::AudioClip;
use crate::core::balance::Balance;
use crate::core::cost::Cost;

const ADDRESS: &str = "https://api.elevenlabs.io";
/// How long the server may stay silent.
const PATIENCE: Duration = Duration::from_secs(30);
/// Shorter audio is refused by the API.
const SHORTEST_AUDIO: Duration = Duration::from_millis(100);

pub struct ElevenLabs {
    http: Client,
    address: String,
    key: ApiKey,
    patience: Duration,
}

impl ElevenLabs {
    pub fn new(key: ApiKey) -> Self {
        Self::build(ADDRESS.into(), key, PATIENCE, true)
    }

    /// Only tests can talk to another server.
    #[cfg(test)]
    pub(crate) fn at(address: String, key: ApiKey, patience: Duration) -> Self {
        Self::build(address, key, patience, false)
    }

    fn build(address: String, key: ApiKey, patience: Duration, https_only: bool) -> Self {
        let http = Client::builder()
            .https_only(https_only)
            // By default the client sends some refused requests again, and a
            // second transcription could be charged.
            .retry(retry::never())
            // A redirect would hand the key to another address.
            .redirect(redirect::Policy::none())
            .build()
            .expect("the options above are always valid");
        Self {
            http,
            address,
            key,
            patience,
        }
    }

    /// Tests the key without sending audio, so it costs nothing.
    ///
    /// It does not prove that the key may transcribe.
    pub async fn check_key(&self) -> KeyCheck {
        match self.read_balance().await {
            Ok(balance) => KeyCheck::Valid { balance },
            Err(ProviderError::MissingPermission) => KeyCheck::ValidWithoutBalance,
            Err(ProviderError::InvalidApiKey) => KeyCheck::Invalid,
            Err(ProviderError::Forbidden) => KeyCheck::NetworkBlocked,
            Err(ProviderError::Offline | ProviderError::TimedOut) => KeyCheck::Offline,
            Err(ProviderError::ServiceDown) => KeyCheck::ServiceDown,
            Err(ProviderError::RateLimited) => KeyCheck::RateLimited,
            Err(
                ProviderError::OutOfCredits
                | ProviderError::AudioTooShort
                | ProviderError::Unexpected { .. },
            ) => KeyCheck::Unexpected,
        }
    }

    async fn send_audio(
        &self,
        audio: &AudioClip,
        options: &TranscribeOptions,
    ) -> Result<Transcript, ProviderError> {
        if audio.duration() < SHORTEST_AUDIO {
            return Err(ProviderError::AudioTooShort);
        }
        let progress = Progress::new();
        let pcm = audio.to_pcm();
        let length = pcm.len() as u64;
        let file = Part::stream_with_length(progress.body(pcm), length).file_name("speech.pcm");
        let mut form = Form::new()
            .text("model_id", options.model.clone())
            .text("file_format", "pcm_s16le_16")
            .text("tag_audio_events", "false")
            .text("no_verbatim", options.no_verbatim.to_string());
        if let Some(language) = &options.language {
            form = form.text("language_code", language.clone());
        }
        let request = self
            .http
            .post(format!("{}/v1/speech-to-text", self.address))
            .multipart(form.part("file", file));

        let (headers, body) = self.exchange(request, &progress).await?;
        let answer: SpeechAnswer = parse(&body)?;
        let cost = header(&headers, "character-cost")
            .and_then(|cost| cost.parse().ok())
            .filter(|cost: &f64| cost.is_finite() && *cost >= 0.0)
            .map_or(Cost::Unknown, Cost::Exact);
        Ok(Transcript {
            text: answer.text,
            cost,
            request_id: header(&headers, "request-id")
                .map(str::to_owned)
                .or(answer.transcription_id),
        })
    }

    async fn read_balance(&self) -> Result<Balance, ProviderError> {
        let request = self
            .http
            .get(format!("{}/v1/user/subscription", self.address));
        let (_, body) = self.exchange(request, &Progress::new()).await?;
        let answer: SubscriptionAnswer = parse(&body)?;
        Ok(Balance {
            used: answer.character_count,
            limit: answer.character_limit,
            renews_at: answer.next_character_count_reset_unix,
        })
    }

    /// Sends one request, once, and reads the whole answer.
    async fn exchange(
        &self,
        request: RequestBuilder,
        progress: &Progress,
    ) -> Result<(HeaderMap, Vec<u8>), ProviderError> {
        let mut key =
            HeaderValue::from_str(self.key.expose()).map_err(|_| ProviderError::InvalidApiKey)?;
        // Keeps the key out of the `Debug` of the request.
        key.set_sensitive(true);
        let request = request.header("xi-api-key", key);
        let work = async {
            let response = request.send().await.map_err(|_| ProviderError::Offline)?;
            progress.touch();
            read(response).await
        };
        progress
            .guard(self.patience, work)
            .await
            .unwrap_or(Err(ProviderError::TimedOut))
    }
}

impl std::fmt::Debug for ElevenLabs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ElevenLabs")
    }
}

impl Transcriber for ElevenLabs {
    fn id(&self) -> ProviderId {
        ProviderId::ElevenLabs
    }

    fn transcribe<'a>(
        &'a self,
        audio: &'a AudioClip,
        options: &'a TranscribeOptions,
    ) -> BoxFuture<'a, Result<Transcript, ProviderError>> {
        self.send_audio(audio, options).boxed()
    }

    fn balance(&self) -> BoxFuture<'_, Result<Option<Balance>, ProviderError>> {
        self.read_balance().map(|balance| balance.map(Some)).boxed()
    }
}

#[derive(Deserialize)]
struct SpeechAnswer {
    text: String,
    transcription_id: Option<String>,
}

#[derive(Deserialize)]
struct SubscriptionAnswer {
    character_count: i64,
    character_limit: i64,
    next_character_count_reset_unix: Option<i64>,
}

#[derive(Default, Deserialize)]
struct ErrorAnswer {
    detail: ErrorDetail,
}

#[derive(Default, Deserialize)]
struct ErrorDetail {
    code: Option<String>,
    /// Older name of `code`.
    status: Option<String>,
}

fn parse<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, ProviderError> {
    // The error of the parser can quote the body, so it stops here.
    serde_json::from_slice(body).map_err(|_| ProviderError::Unexpected {
        status: StatusCode::OK.as_u16(),
    })
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

async fn read(response: Response) -> Result<(HeaderMap, Vec<u8>), ProviderError> {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .bytes()
        .await
        .map_err(|_| ProviderError::Offline)?
        .to_vec();
    if status == StatusCode::OK {
        return Ok((headers, body));
    }
    let answer: ErrorAnswer = serde_json::from_slice(&body).unwrap_or_default();
    let code = answer.detail.code.or(answer.detail.status);
    Err(explain(status, code.as_deref()))
}

/// The code says more than the HTTP status: 403 stands both for a missing
/// permission and for an address the key does not accept.
fn explain(status: StatusCode, code: Option<&str>) -> ProviderError {
    match code {
        Some("invalid_api_key" | "missing_api_key") => ProviderError::InvalidApiKey,
        Some("insufficient_permissions" | "missing_permissions") => {
            ProviderError::MissingPermission
        }
        Some("insufficient_credits" | "quota_exceeded") => ProviderError::OutOfCredits,
        Some("rate_limit_exceeded" | "concurrent_limit_exceeded" | "system_busy") => {
            ProviderError::RateLimited
        }
        Some("internal_error" | "service_unavailable" | "maintenance") => {
            ProviderError::ServiceDown
        }
        _ => match status {
            StatusCode::UNAUTHORIZED => ProviderError::InvalidApiKey,
            StatusCode::PAYMENT_REQUIRED => ProviderError::OutOfCredits,
            StatusCode::FORBIDDEN => ProviderError::Forbidden,
            StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited,
            status if status.is_server_error() => ProviderError::ServiceDown,
            status => ProviderError::Unexpected {
                status: status.as_u16(),
            },
        },
    }
}

#[cfg(test)]
pub(crate) mod fake_server;
#[cfg(test)]
mod tests;
