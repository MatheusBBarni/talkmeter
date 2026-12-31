//! Speech-to-text providers behind one contract.

mod apart;
pub mod elevenlabs;
mod key;
mod key_store;
mod settle;

use futures::future::BoxFuture;

pub(crate) use apart::on_own_thread;
pub use key::ApiKey;
pub use key_store::{KeyCheck, KeyStore, KeyStoreError, SavedKey};
pub use settle::{Settled, settle_cost};

use crate::core::audio::AudioClip;
use crate::core::balance::Balance;
use crate::core::cost::Cost;
use crate::core::machine::Event;
use crate::core::overlay::FailureKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderId {
    ElevenLabs,
}

/// What every provider does.
pub trait Transcriber: Send + Sync {
    fn id(&self) -> ProviderId;

    /// Sends the audio once. A failure is never sent again from here, because
    /// it could be charged twice. Dropping the future cancels the request.
    fn transcribe<'a>(
        &'a self,
        audio: &'a AudioClip,
        options: &'a TranscribeOptions,
    ) -> BoxFuture<'a, Result<Transcript, ProviderError>>;

    /// Credits of the account, or `None` when the provider has no such thing.
    fn balance(&self) -> BoxFuture<'_, Result<Option<Balance>, ProviderError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscribeOptions {
    pub model: String,
    /// ISO 639 code, or `None` to let the provider find out.
    pub language: Option<String>,
    /// Leave out hesitations, filler words and false starts. When off, the text
    /// comes out as it was spoken.
    ///
    /// The provider does it, because it hears the speech. A list of words of
    /// our own would get it wrong: "um" is a hesitation in English and an
    /// article in Portuguese.
    pub no_verbatim: bool,
}

impl Default for TranscribeOptions {
    fn default() -> Self {
        Self {
            model: "scribe_v3".into(),
            language: None,
            no_verbatim: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub text: String,
    /// `Cost::Unknown` when the answer does not say. See [`settle_cost`].
    pub cost: Cost,
    /// Finds this request in the log of the provider.
    pub request_id: Option<String>,
}

/// Why a request failed.
///
/// There is no text from the server or from the HTTP client in here on
/// purpose. Either could repeat the API key, and this ends up in logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("the API key was rejected")]
    InvalidApiKey,
    #[error("the API key does not have the permission for this")]
    MissingPermission,
    /// Such as an address outside the list the key accepts.
    #[error("the provider refused the request")]
    Forbidden,
    #[error("the account is out of credits")]
    OutOfCredits,
    #[error("too many requests")]
    RateLimited,
    #[error("the provider could not be reached")]
    Offline,
    #[error("the provider took too long to answer")]
    TimedOut,
    #[error("the provider is out of service")]
    ServiceDown,
    #[error("the recording is too short")]
    AudioTooShort,
    #[error("unexpected answer from the provider (HTTP {status})")]
    Unexpected { status: u16 },
}

impl From<Result<Transcript, ProviderError>> for Event {
    fn from(result: Result<Transcript, ProviderError>) -> Self {
        match result {
            Ok(Transcript { text, cost, .. }) => Self::Transcribed { text, cost },
            Err(error) => Self::TranscriptionFailed(error.into()),
        }
    }
}

impl From<ProviderError> for FailureKind {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::InvalidApiKey => Self::InvalidApiKey,
            ProviderError::MissingPermission => Self::MissingPermission,
            ProviderError::OutOfCredits => Self::OutOfCredits,
            ProviderError::RateLimited => Self::RateLimited,
            ProviderError::Offline => Self::Offline,
            ProviderError::TimedOut => Self::TimedOut,
            ProviderError::Forbidden
            | ProviderError::ServiceDown
            | ProviderError::AudioTooShort
            | ProviderError::Unexpected { .. } => Self::Other,
        }
    }
}
