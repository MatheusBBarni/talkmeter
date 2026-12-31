use std::sync::Arc;
use std::time::Instant;

use super::fake_server::{Reply, Server};
use super::*;
use crate::logs;
use crate::providers::KeyStore;
use crate::storage::Keys;
use crate::storage::testing::FakeVault;

/// Obviously not a real key.
const FAKE_KEY: &str = "fake-key-for-tests-not-real-0000";

/// Response of the speech-to-text page, as published.
/// <https://elevenlabs.io/docs/api-reference/speech-to-text/convert>
const HELLO: &str = r#"{
  "language_code": "en",
  "language_probability": 0.98,
  "text": "Hello world!",
  "words": [
    {
      "text": "Hello",
      "start": 0,
      "end": 0.5,
      "type": "word",
      "speaker_id": "speaker_1",
      "logprob": -0.124
    }
  ]
}"#;

/// Part of the response of the subscription page, with its values.
/// <https://elevenlabs.io/docs/api-reference/user/subscription/get>
const SUBSCRIPTION: &str = r#"{
  "tier": "starter",
  "character_count": 1000,
  "character_limit": 10000,
  "next_character_count_reset_unix": 1738356858,
  "status": "active",
  "currency": "usd"
}"#;

/// The envelope of the errors page. `message` repeats the key on purpose, as
/// a careless server could.
/// <https://elevenlabs.io/docs/eleven-api/resources/errors>
fn error(status: u16, kind: &str, code: &str) -> Reply {
    Reply::json(
        status,
        format!(
            r#"{{"detail": {{"type": "{kind}", "code": "{code}",
                "message": "Something about {FAKE_KEY}", "status": "{code}",
                "request_id": "3c807fc4c3a1705f9638ecc764a91c01"}}}}"#
        ),
    )
}

/// A key without a permission, as the service was seen answering: 401, with
/// `status` and no `code`. The errors page does not list it. See
/// `docs/decisions.md`.
const MISSING_PERMISSIONS: &str = r#"{"detail": {
    "status": "missing_permissions",
    "message": "The API key you used is missing the permission user_read to execute this operation."
}}"#;

/// Every error of the errors page that this app tells apart.
const ERRORS: [(u16, &str, &str, ProviderError); 10] = {
    use ProviderError::*;
    [
        (
            401,
            "authentication_error",
            "invalid_api_key",
            InvalidApiKey,
        ),
        (
            401,
            "authentication_error",
            "missing_api_key",
            InvalidApiKey,
        ),
        (
            403,
            "authorization_error",
            "insufficient_permissions",
            MissingPermission,
        ),
        (
            402,
            "payment_required",
            "insufficient_credits",
            OutOfCredits,
        ),
        (429, "rate_limit_error", "rate_limit_exceeded", RateLimited),
        (
            429,
            "rate_limit_error",
            "concurrent_limit_exceeded",
            RateLimited,
        ),
        (429, "rate_limit_error", "system_busy", RateLimited),
        (500, "internal_error", "internal_error", ServiceDown),
        (
            503,
            "service_unavailable",
            "service_unavailable",
            ServiceDown,
        ),
        (503, "service_unavailable", "maintenance", ServiceDown),
    ]
};

fn client_with(server: &Server, patience: Duration) -> ElevenLabs {
    let key = ApiKey::new(FAKE_KEY).unwrap();
    ElevenLabs::at(server.address.clone(), key, patience)
}

fn client(server: &Server) -> ElevenLabs {
    client_with(server, Duration::from_secs(20))
}

fn second_of_speech() -> AudioClip {
    AudioClip::new((0..16_000).map(|n| (n % 251) as i16 - 125).collect())
}

async fn transcribe(client: &ElevenLabs) -> Result<Transcript, ProviderError> {
    client
        .transcribe(&second_of_speech(), &TranscribeOptions::default())
        .await
}

// RF-07 to RF-10: what is sent.

#[tokio::test]
async fn the_request_follows_the_documentation() {
    let server = Server::start(Reply::json(200, HELLO));
    transcribe(&client(&server)).await.unwrap();
    let requests = server.requests();
    let [request] = requests.as_slice() else {
        panic!("one request, not {}", requests.len());
    };
    assert_eq!(request.line, "POST /v1/speech-to-text HTTP/1.1");
    assert_eq!(request.headers["xi-api-key"], FAKE_KEY);
    assert_eq!(request.text_field("model_id").unwrap(), "scribe_v3");
    assert_eq!(request.text_field("file_format").unwrap(), "pcm_s16le_16");
    assert_eq!(request.text_field("tag_audio_events").unwrap(), "false");
    assert_eq!(request.text_field("no_verbatim").unwrap(), "true");
    assert_eq!(request.field("language_code"), None);
    assert_eq!(request.field("file").unwrap(), second_of_speech().to_pcm());
}

#[tokio::test]
async fn the_options_of_the_user_are_sent() {
    let server = Server::start(Reply::json(200, HELLO));
    let options = TranscribeOptions {
        model: "scribe_v2".into(),
        language: Some("pt".into()),
        no_verbatim: false,
    };
    client(&server)
        .transcribe(&second_of_speech(), &options)
        .await
        .unwrap();
    let request = &server.requests()[0];
    assert_eq!(request.text_field("model_id").unwrap(), "scribe_v2");
    assert_eq!(request.text_field("language_code").unwrap(), "pt");
    assert_eq!(request.text_field("no_verbatim").unwrap(), "false");
    assert_eq!(request.text_field("tag_audio_events").unwrap(), "false");
}

#[tokio::test]
async fn a_long_recording_arrives_whole() {
    let server = Server::start(Reply::json(200, HELLO));
    let clip = AudioClip::new((0..16_000 * 60).map(|n| n as i16).collect());
    client(&server)
        .transcribe(&clip, &TranscribeOptions::default())
        .await
        .unwrap();
    assert!(server.requests()[0].field("file").unwrap() == clip.to_pcm());
}

#[tokio::test]
async fn audio_below_the_minimum_is_not_sent() {
    let server = Server::start(Reply::json(200, HELLO));
    let clip = AudioClip::new(vec![0; 1_599]);
    let result = client(&server)
        .transcribe(&clip, &TranscribeOptions::default())
        .await;
    assert_eq!(result, Err(ProviderError::AudioTooShort));
    assert!(server.requests().is_empty());
}

// What comes back.

#[tokio::test]
async fn the_text_comes_back_as_it_was_sent() {
    let server = Server::start(Reply::json(200, HELLO));
    let transcript = transcribe(&client(&server)).await.unwrap();
    assert_eq!(transcript.text, "Hello world!");
}

#[tokio::test]
async fn silence_comes_back_as_an_empty_text() {
    let body = r#"{"language_code": "en", "language_probability": 0.1, "text": "", "words": []}"#;
    let server = Server::start(Reply::json(200, body));
    assert_eq!(transcribe(&client(&server)).await.unwrap().text, "");
}

#[tokio::test]
async fn the_cost_is_exact_only_when_the_answer_reports_it() {
    for (value, cost) in [
        (Some("12"), Cost::Exact(12.0)),
        (Some("0.5"), Cost::Exact(0.5)),
        (Some("free"), Cost::Unknown),
        (Some("NaN"), Cost::Unknown),
        (Some("-1"), Cost::Unknown),
        (None, Cost::Unknown),
    ] {
        let mut reply = Reply::json(200, HELLO);
        if let Some(value) = value {
            reply = reply.with("character-cost", value);
        }
        let server = Server::start(reply);
        let transcript = transcribe(&client(&server)).await.unwrap();
        assert_eq!(transcript.cost, cost, "{value:?}");
    }
}

#[tokio::test]
async fn the_request_is_identified_by_the_header_or_by_the_body() {
    let with_id = HELLO.replacen('{', r#"{"transcription_id": "from-body","#, 1);
    let both = Reply::json(200, &with_id).with("request-id", "from-header");
    for (reply, id) in [
        (both, Some("from-header")),
        (Reply::json(200, &with_id), Some("from-body")),
        (Reply::json(200, HELLO), None),
    ] {
        let server = Server::start(reply);
        let transcript = transcribe(&client(&server)).await.unwrap();
        assert_eq!(transcript.request_id.as_deref(), id);
    }
}

// RF-11: failures, each one sent exactly once.

#[tokio::test]
async fn every_documented_error_is_told_apart_and_sent_once() {
    for (status, kind, code, expected) in ERRORS {
        let server = Server::start(error(status, kind, code));
        assert_eq!(transcribe(&client(&server)).await, Err(expected), "{code}");
        assert_eq!(server.requests().len(), 1, "{code}");
    }
}

#[tokio::test]
async fn the_code_decides_and_the_status_is_the_fallback() {
    for (reply, expected) in [
        // An address outside the list of the key. The documentation gives the
        // status and no code.
        (Reply::json(403, "{}"), ProviderError::Forbidden),
        (Reply::json(401, "{}"), ProviderError::InvalidApiKey),
        (
            error(401, "authentication_error", "insufficient_permissions"),
            ProviderError::MissingPermission,
        ),
        (
            Reply::json(401, r#"{"detail": {"status": "quota_exceeded"}}"#),
            ProviderError::OutOfCredits,
        ),
        (
            Reply::json(401, MISSING_PERMISSIONS),
            ProviderError::MissingPermission,
        ),
        (
            Reply::json(502, "<html>Bad gateway</html>"),
            ProviderError::ServiceDown,
        ),
        // The validation error of the speech-to-text page has a list there.
        (
            Reply::json(
                422,
                r#"{"detail": [{"loc": ["body"], "msg": "x", "type": "y"}]}"#,
            ),
            ProviderError::Unexpected { status: 422 },
        ),
        (
            Reply::json(200, "not json"),
            ProviderError::Unexpected { status: 200 },
        ),
    ] {
        let server = Server::start(reply.clone());
        assert_eq!(
            transcribe(&client(&server)).await,
            Err(expected),
            "{reply:?}"
        );
        assert_eq!(server.requests().len(), 1);
    }
}

#[tokio::test]
async fn a_dropped_connection_is_sent_once() {
    let server = Server::start(Reply::HangUp);
    assert_eq!(
        transcribe(&client(&server)).await,
        Err(ProviderError::Offline)
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn nobody_listening_means_offline() {
    // The port was free a moment ago and nothing took it since.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let key = ApiKey::new(FAKE_KEY).unwrap();
    let client = ElevenLabs::at(address, key, Duration::from_secs(20));
    assert_eq!(transcribe(&client).await, Err(ProviderError::Offline));
}

#[tokio::test]
async fn a_silent_server_times_out_and_gets_a_single_request() {
    let server = Server::start(Reply::Silence);
    let patience = Duration::from_millis(300);
    let start = Instant::now();
    let result = transcribe(&client_with(&server, patience)).await;
    assert_eq!(result, Err(ProviderError::TimedOut));
    assert!(start.elapsed() >= patience);
    server.wait_for_hang_up().await;
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn the_app_waits_for_thirty_seconds() {
    let client = ElevenLabs::new(ApiKey::new(FAKE_KEY).unwrap());
    assert_eq!(client.patience, Duration::from_secs(30));
    assert_eq!(client.address, "https://api.elevenlabs.io");
}

#[tokio::test]
async fn cancelling_closes_the_connection() {
    let server = Server::start(Reply::Silence);
    let client = client(&server);
    let request = tokio::spawn(async move { transcribe(&client).await });
    server.wait_for_request().await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    server.wait_for_hang_up().await;
    assert_eq!(server.requests().len(), 1);
}

/// The HTTP client only knows how to take the usual headers off a redirect,
/// and `xi-api-key` is not one of them.
///
/// It never follows a 307 with a recording, because it cannot send the stream
/// again, but it would follow a 303, and any redirect of the balance.
#[tokio::test]
async fn a_redirect_does_not_take_the_key_elsewhere() {
    for status in [301, 302, 303, 307, 308] {
        let elsewhere = Server::start(Reply::json(200, HELLO));
        let target = format!("{}/elsewhere", elsewhere.address);
        let server = Server::start(Reply::json(status, "").with("location", target));
        let client = client(&server);
        let refused = ProviderError::Unexpected { status };
        assert_eq!(transcribe(&client).await, Err(refused));
        assert_eq!(client.balance().await, Err(refused));
        assert_eq!(server.requests().len(), 2, "{status}");
        assert!(elsewhere.requests().is_empty(), "{status}");
    }
}

// The balance and the test of the key.

#[tokio::test]
async fn the_balance_is_read_from_the_subscription() {
    let server = Server::start(Reply::json(200, SUBSCRIPTION));
    let balance = client(&server).balance().await.unwrap().unwrap();
    assert_eq!(
        balance,
        Balance {
            used: 1_000,
            limit: 10_000,
            renews_at: Some(1_738_356_858),
        }
    );
    let request = &server.requests()[0];
    assert_eq!(request.line, "GET /v1/user/subscription HTTP/1.1");
    assert_eq!(request.headers["xi-api-key"], FAKE_KEY);
}

#[tokio::test]
async fn a_subscription_without_a_renewal_date_is_fine() {
    let body = r#"{"character_count": 1, "character_limit": 2,
                   "next_character_count_reset_unix": null}"#;
    let server = Server::start(Reply::json(200, body));
    let balance = client(&server).balance().await.unwrap().unwrap();
    assert_eq!(balance.renews_at, None);
}

#[tokio::test]
async fn testing_the_key_tells_every_case_apart_and_sends_no_audio() {
    let balance = Balance {
        used: 1_000,
        limit: 10_000,
        renews_at: Some(1_738_356_858),
    };
    let cases = [
        (Reply::json(200, SUBSCRIPTION), KeyCheck::Valid { balance }),
        (
            error(403, "authorization_error", "insufficient_permissions"),
            KeyCheck::ValidWithoutBalance,
        ),
        (
            Reply::json(401, MISSING_PERMISSIONS),
            KeyCheck::ValidWithoutBalance,
        ),
        (
            error(401, "authentication_error", "invalid_api_key"),
            KeyCheck::Invalid,
        ),
        (Reply::json(403, "{}"), KeyCheck::NetworkBlocked),
        (Reply::HangUp, KeyCheck::Offline),
        (
            error(503, "service_unavailable", "service_unavailable"),
            KeyCheck::ServiceDown,
        ),
        (
            error(429, "rate_limit_error", "rate_limit_exceeded"),
            KeyCheck::RateLimited,
        ),
        (Reply::json(200, "{}"), KeyCheck::Unexpected),
        (Reply::json(404, "{}"), KeyCheck::Unexpected),
    ];
    for (reply, expected) in cases {
        let server = Server::start(reply);
        assert_eq!(client(&server).check_key().await, expected);
        let lines: Vec<_> = server.requests().into_iter().map(|r| r.line).collect();
        assert_eq!(
            lines,
            ["GET /v1/user/subscription HTTP/1.1"],
            "{expected:?}"
        );
    }
}

// RNF-01: the key stays out of sight.

#[tokio::test]
async fn the_key_never_shows_up_in_a_log_an_error_or_a_debug() {
    logs::capture();
    log::trace!("the log is on");

    let mut shown = String::new();
    let mut replies: Vec<_> = ERRORS
        .iter()
        .map(|(status, kind, code, _)| error(*status, kind, code))
        .collect();
    replies.push(Reply::json(200, format!("not json {FAKE_KEY}")));
    replies.push(Reply::json(200, HELLO));
    replies.push(Reply::HangUp);
    for reply in replies {
        let server = Server::start(reply);
        let client = client(&server);
        let result = transcribe(&client).await;
        assert!(server.requests()[0].headers["xi-api-key"] == FAKE_KEY);
        shown += &format!("{client:?} {result:?} {:?}\n", client.key);
        if let Err(error) = result {
            shown += &error.to_string();
        }
        shown += &format!("{:?}", client.check_key().await);

        let vault = FakeVault::default();
        let address = server.address.clone();
        let check = move |key: ApiKey| {
            let client = ElevenLabs::at(address.clone(), key, Duration::from_secs(20));
            async move { client.check_key().await }.boxed()
        };
        let keys = Keys::new(Arc::new(vault.clone()), Arc::new(check));
        let saved = keys.save(ApiKey::new(FAKE_KEY).unwrap());
        assert!(saved.is_ok());
        shown += &format!("{saved:?} {:?} {:?}", keys.saved(), keys.check(None).await);
        assert_eq!(
            server.requests().len(),
            3,
            "the last one is of the saved key"
        );
        vault.fail();
        let refused = keys.save(ApiKey::new(FAKE_KEY).unwrap());
        shown += &format!(
            "{refused:?} {:?} {:?}",
            keys.saved(),
            keys.check(None).await
        );
    }

    let logs = logs::captured();
    assert!(logs.contains("the log is on"), "the capture is not working");
    for text in [&shown, &logs] {
        assert!(!text.contains(FAKE_KEY));
        assert!(!text.contains("fake-key"));
    }
}

#[tokio::test]
async fn testing_a_key_against_a_silent_server_ends_and_blames_the_connection() {
    let server = Server::start(Reply::Silence);
    let client = client_with(&server, Duration::from_millis(100));
    assert_eq!(client.check_key().await, KeyCheck::Offline);
    server.wait_for_hang_up().await;
}
