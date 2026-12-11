//! In-place cassette replay conformance tests and unit test port for Azure OpenAI & Foundry.
//!
//! Replays all Azure Chat Completions cassettes in `packages/ai/test/fixtures/recordings/azure/`
//! bit-for-bit, and covers Azure auth (`api-key`, stripping `authorization`, per-request `api_key`),
//! URL routing (`resourceName`, Foundry `/models` proxy URL, `useDeploymentBasedUrls`, `api-version`,
//! `queryParams`), GPT-5 defaults, affinity, unknown `native` pass-through, and configuration errors.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use opencode_ai::providers::azure;
use opencode_ai::transport::{BoxFuture, HttpRequest, HttpResponse, Transport, TransportError};
use opencode_ai::{
    AiErrorReason, Client, FinishReason, HttpOptions, ModelDefinition, Request, Timeout,
    TimeoutConfig, TimeoutScope,
};
use opencode_ai_replay::{CassetteTransport, ReplayOptions};
use serde_json::{Map, json};

fn client_for(cassette: &str) -> (Client, CassetteTransport) {
    let transport =
        CassetteTransport::load(cassette, ReplayOptions::default()).expect("cassette loads");
    let client = Client::builder()
        .transport(Arc::new(transport.clone()))
        .build()
        .unwrap();
    (client, transport)
}

fn compile_client() -> Client {
    struct NoopTransport;
    impl Transport for NoopTransport {
        fn send(&self, _req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
            Box::pin(async move {
                Ok(HttpResponse {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: Box::pin(futures_util::stream::empty()),
                })
            })
        }
    }
    Client::builder()
        .transport(Arc::new(NoopTransport))
        .build()
        .unwrap()
}

// =============================================================================
// 1. RECORDED CASSETTE TESTS (Azure Chat Completions in place)
// =============================================================================

#[tokio::test]
async fn replays_azure_chat_streams_text() {
    let (client, transport) = client_for("azure/chat-streams-text");
    let model = azure::resource("aiden-azury-group")
        .api_key("fixture")
        .build()
        .unwrap()
        .model_with("gpt-5.6-luna", ModelDefinition::api("chat-completions"))
        .unwrap();

    let res = client
        .generate(Request::prompt(model, "Reply with exactly one word: hello"))
        .await
        .unwrap();
    assert_eq!(res.finish.reason, FinishReason::Stop);
    assert!(
        res.message.text().to_ascii_lowercase().contains("hello"),
        "got {:?}",
        res.message.text()
    );
    transport.assert_exhausted();
}

#[tokio::test]
async fn replays_azure_chat_streams_text_from_a_foundry_models_url() {
    let (client, transport) = client_for("azure/chat-streams-text-from-a-foundry-models-url");
    let model = azure::base_url("https://aiden-azury-group.services.ai.azure.com/models")
        .api_key("fixture")
        .build()
        .unwrap()
        .model_with("Kimi-K2.5", ModelDefinition::api("chat-completions"))
        .unwrap();

    let res = client
        .generate(Request::prompt(model, "Reply with exactly one word: hello"))
        .await
        .unwrap();
    assert_eq!(res.finish.reason, FinishReason::Stop);
    assert!(
        res.message.text().to_ascii_lowercase().contains("hello"),
        "got {:?}",
        res.message.text()
    );
    transport.assert_exhausted();
}

// =============================================================================
// 2. UNIT TESTS (port of packages/ai/test/provider/azure.test.ts + URL/auth/options)
// =============================================================================

#[test]
fn requires_resource_name_or_base_url() {
    let err = azure::builder().api_key("k").build().unwrap_err();
    assert!(matches!(
        err.reason(),
        AiErrorReason::ProviderConfiguration { provider, message }
            if provider == "azure" && message == "Azure requires resourceName or baseURL"
    ));
}

#[test]
fn sends_api_key_header_strips_stale_authorization_and_honors_per_request_key() {
    let client = compile_client();
    let provider = azure::resource("fixture")
        .api_key("k1")
        .header("authorization", "Bearer stale")
        .build()
        .unwrap();
    let model = provider
        .model_with("gpt-5", ModelDefinition::api("chat-completions"))
        .unwrap();

    // Default configured key
    let compiled1 = client
        .compile_request(&Request::prompt(model.clone(), "Hi"))
        .unwrap();
    assert_eq!(
        compiled1.http_request.url,
        "https://fixture.openai.azure.com/openai/v1/chat/completions?api-version=v1"
    );
    assert_eq!(
        compiled1
            .http_request
            .headers
            .get("api-key")
            .map(String::as_str),
        Some("k1")
    );
    assert!(!compiled1.http_request.headers.contains_key("authorization"));

    // Per-request api_key replaces api-key and never sends Authorization
    let compiled2 = client
        .compile_request(
            &Request::prompt(model, "Hi")
                .api_key("k2")
                .http(HttpOptions::default().header("authorization", "Bearer per-call-stale")),
        )
        .unwrap();
    assert_eq!(
        compiled2
            .http_request
            .headers
            .get("api-key")
            .map(String::as_str),
        Some("k2")
    );
    assert!(!compiled2.http_request.headers.contains_key("authorization"));
}

#[test]
fn routes_deployment_urls_custom_api_version_query_params_and_proxy_base_url() {
    let client = compile_client();

    // Deployment-based URLs: /deployments/<model>/chat/completions?api-version=...
    let deployment_model = azure::resource("my-resource")
        .api_key("k")
        .api_version("2025-04-01-preview")
        .query_param("extra", "1")
        .use_deployment_based_urls(true)
        .build()
        .unwrap()
        .model("my-gpt-deployment");
    let compiled = client
        .compile_request(&Request::prompt(deployment_model, "Hi"))
        .unwrap();
    assert_eq!(
        compiled.http_request.url,
        "https://my-resource.openai.azure.com/openai/deployments/my-gpt-deployment/chat/completions?api-version=2025-04-01-preview&extra=1"
    );

    // Non-openai.azure.com proxy / Foundry URL omits api-version while forwarding custom query_params
    let foundry_model = azure::base_url("https://my-resource.services.ai.azure.com/models/")
        .api_key("k")
        .query_param("tenant", "acme")
        .build()
        .unwrap()
        .model("Kimi-K2.5");
    let compiled_foundry = client
        .compile_request(&Request::prompt(foundry_model, "Hi"))
        .unwrap();
    assert_eq!(
        compiled_foundry.http_request.url,
        "https://my-resource.services.ai.azure.com/models/chat/completions?tenant=acme"
    );

    // Explicit openai.azure.com base_url still appends /v1 and api-version
    let explicit_azure = azure::base_url("https://custom.openai.azure.com/openai/")
        .api_key("k")
        .build()
        .unwrap()
        .model("gpt-4.1-mini");
    let compiled_explicit = client
        .compile_request(&Request::prompt(explicit_azure, "Hi"))
        .unwrap();
    assert_eq!(
        compiled_explicit.http_request.url,
        "https://custom.openai.azure.com/openai/v1/chat/completions?api-version=v1"
    );
}

#[test]
fn applies_openai_defaults_affinity_unknown_native_passthrough_and_http_overlay() {
    let client = compile_client();
    let provider = azure::resource("fixture").api_key("k").build().unwrap();

    // GPT-5 reasoning model gets store=false + reasoning_effort=medium
    let gpt5 = provider.model("gpt-5.4");
    let compiled5 = client
        .compile_request(
            &Request::prompt(gpt5, "Hi")
                .affinity("session-abc")
                .native_entry("future_azure_param", json!("enabled")),
        )
        .unwrap();
    assert_eq!(compiled5.body["store"], json!(false));
    assert_eq!(compiled5.body["reasoning_effort"], json!("medium"));
    assert_eq!(compiled5.body["prompt_cache_key"], json!("session-abc"));
    assert_eq!(compiled5.body["future_azure_param"], json!("enabled"));

    // gpt-5-chat and non-gpt-5 get store=false without reasoning_effort
    for id in ["gpt-5-chat", "gpt-5-pro", "gpt-4.1-mini"] {
        let m = provider.model(id);
        let body = client
            .compile_request(&Request::prompt(m, "Hi"))
            .unwrap()
            .body;
        assert_eq!(body["store"], json!(false));
        assert!(
            body.get("reasoning_effort").is_none(),
            "unexpected reasoning_effort for {id}"
        );
    }

    // http.body overlay wins over defaults
    let mut overlay = Map::new();
    overlay.insert("store".into(), json!(true));
    let compiled_override = client
        .compile_request(
            &Request::prompt(provider.model("gpt-4.1-mini"), "Hi")
                .http(HttpOptions::default().body(overlay)),
        )
        .unwrap();
    assert_eq!(compiled_override.body["store"], json!(true));
}

#[tokio::test]
async fn enforces_azure_headers_timeout_deterministically() {
    struct HangingHeadersTransport;
    impl Transport for HangingHeadersTransport {
        fn send(&self, _req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
            Box::pin(async move {
                futures_util::future::pending::<()>().await;
                Ok(HttpResponse {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: Box::pin(futures_util::stream::iter(vec![Ok(Bytes::new())])),
                })
            })
        }
    }
    let client = Client::builder()
        .transport(Arc::new(HangingHeadersTransport))
        .build()
        .unwrap();
    let model = azure::resource("fixture")
        .api_key("k")
        .build()
        .unwrap()
        .model("gpt-4.1-mini");
    let err = client
        .generate(
            Request::prompt(model, "Hi").http(HttpOptions::default().timeout(TimeoutConfig {
                headers: Some(Timeout::Duration(Duration::ZERO)),
                ..TimeoutConfig::default()
            })),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err.reason(),
        AiErrorReason::Timeout {
            scope: Some(TimeoutScope::Headers),
            ..
        }
    ));
    assert!(err.is_retryable());
}
