//! The hub's answers exactly as its device-login schema writes them, and nothing else: each endpoint's fields, their
//! types, `expires_at` in RFC 3339 UTC with milliseconds and `Z`, error bodies `{error, message}`. A field missing,
//! misnamed or of another type is refused by name; the client accepts no other spelling.
mod fake;

use fake::{hub, TOKEN};
use nibux_hub::{login, models, Expiry, Hub, HubError, Token};
use nibux_tls::Tls;
use serde_json::{json, Value};
use std::time::Duration;

fn client(url: &str) -> Hub {
    Hub::new(url, Tls::default()).unwrap()
}

fn code() -> Value {
    json!({"device_code": "dev-1", "user_code": "CLVP-MJXH", "verification_uri": "https://hub.example/device",
           "verification_uri_complete": "https://hub.example/device?code=CLVP-MJXH", "expires_in": 900, "interval": 5})
}

fn token_answer() -> Value {
    json!({"access_token": TOKEN, "token_type": "Bearer", "expires_in": 2_592_000, "expires_at": "2026-12-31T15:06:46.357Z",
           "scope": "models:read agent", "account": {"id": "cmx4niprb001i9y6vasemosco", "display_name": "staging-tester"}})
}

fn model() -> Value {
    json!({"slug": "Qwen/Qwen3-30B-A3B-Thinking-2507", "family": "llm", "parameters": 30_532_122_624u64,
           "containerBytes": "61347210115", "contextTokens": 262_144, "toolDialect": "json", "vision": false,
           "license": "apache-2.0", "nbxVersion": "0.2", "revision": "5127a9165d6055b92d2f9218736bdfd224ad02ce"})
}

fn lower_bearer() -> Value {
    let mut v = token_answer();
    v["token_type"] = json!("bearer");
    v
}

fn without(mut v: Value, key: &str) -> Value {
    v.as_object_mut().unwrap().remove(key);
    v
}

fn protocol(e: HubError, names: &str) {
    assert!(matches!(&e, HubError::Protocol(said) if said.contains(names)), "{names}: {e:?}");
}

#[test]
fn an_expiry_is_rfc_3339_utc_with_milliseconds_and_z_and_nothing_else() {
    let at = Expiry::parse("2026-12-31T15:06:46.357Z").unwrap();
    assert_eq!((at.text.as_str(), at.seconds), ("2026-12-31T15:06:46.357Z", 1_798_729_606));
    for other in ["2026-12-31T15:06:46Z", "2026-12-31T15:06:46.357+00:00", "2026-12-31", "1798729606", "2026-13-31T15:06:46.357Z",
                  "2026-12-31T15:06:46.357z", " 2026-12-31T15:06:46.357Z"] {
        assert!(Expiry::parse(other).is_none(), "{other}");
    }
}

#[test]
fn the_device_code_has_its_six_fields() {
    let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code()), (200, without(code(), "interval")),
                                                           (200, without(code(), "verification_uri_complete"))])]);
    let hub = client(&url);
    let device = hub.device_code().unwrap();
    assert_eq!((device.user_code.as_str(), device.interval, device.expires_in), ("CLVP-MJXH", 5, 900));
    protocol(hub.device_code().unwrap_err(), "interval");
    protocol(hub.device_code().unwrap_err(), "verification_uri_complete");
}

#[test]
fn the_token_answer_carries_its_expiry_and_a_bearer_spelt_as_the_schema_spells_it() {
    let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code()), (200, code()), (200, code())]),
                            ("/api/auth/device/token", vec![(200, token_answer()), (200, without(token_answer(), "expires_at")),
                                                            (200, lower_bearer())])]);
    let hub = client(&url);
    let mut no_pause = |_: Duration| true;
    let grant = login::wait(&hub, &hub.device_code().unwrap(), &mut no_pause).unwrap();
    assert_eq!((grant.expires_at.text.as_str(), grant.expires_at.seconds), ("2026-12-31T15:06:46.357Z", 1_798_729_606));
    assert_eq!(grant.account.display_name, "staging-tester");
    protocol(login::wait(&hub, &hub.device_code().unwrap(), &mut no_pause).unwrap_err(), "expires_at");
    assert!(login::wait(&hub, &hub.device_code().unwrap(), &mut no_pause).is_err(), "a token answer of another shape");
}

#[test]
fn whoami_has_its_account_expiry_and_scope() {
    let token = Token::parse(TOKEN).unwrap();
    let who = json!({"account": {"id": "cmx4niprb001i9y6vasemosco", "display_name": "staging-tester"},
                     "expires_at": "2026-12-31T15:06:46.357Z", "scope": "models:read agent"});
    let mut seconds_only = who.clone();
    seconds_only["expires_at"] = json!(1_798_729_606u64);
    let (url, _) = hub(vec![("/api/auth/whoami", vec![(200, who.clone()), (200, without(who, "scope")), (200, seconds_only)])]);
    let hub = client(&url);
    let me = hub.whoami(&token).unwrap();
    assert_eq!((me.account.display_name.as_str(), me.expires_at.seconds, me.scope.as_str()), ("staging-tester", 1_798_729_606, "models:read agent"));
    protocol(hub.whoami(&token).unwrap_err(), "scope");
    protocol(hub.whoami(&token).unwrap_err(), "expires_at");
}

#[test]
fn a_revoke_is_200_revoked_true_or_204_and_nothing_else() {
    let token = Token::parse(TOKEN).unwrap();
    let (url, _) = hub(vec![("/api/auth/device/revoke", vec![(200, json!({"revoked": true})), (204, json!({})), (200, json!({}))])]);
    let hub = client(&url);
    hub.revoke(&token).unwrap();
    hub.revoke(&token).unwrap();
    protocol(hub.revoke(&token).unwrap_err(), "revoked");
}

#[test]
fn the_agent_models_are_the_schemas_records_under_models_with_their_total() {
    let token = Token::parse(TOKEN).unwrap();
    let mut fixture = model();
    fixture["fixture"] = json!(true);
    let mut aliased = model();
    aliased.as_object_mut().unwrap().remove("contextTokens");
    aliased["declared_context"] = json!(262_144);
    let mut unknown = model();
    unknown["somethingNew"] = json!(1);
    let mut number_bytes = model();
    number_bytes["containerBytes"] = json!(61_347_210_115u64);
    let (url, _) = hub(vec![("/api/models?agent=1", vec![
        (200, json!({"models": [model(), fixture], "total": 6})),
        (200, json!([model()])),
        (200, json!({"models": [aliased], "total": 1})),
        (200, json!({"models": [unknown], "total": 1})),
        (200, json!({"models": [number_bytes], "total": 1})),
        (200, json!({"models": [model()]}))])]);
    let hub = client(&url);
    let listed = hub.agent_models(&token).unwrap();
    assert_eq!((listed.models.len(), listed.total), (2, 6));
    let first = &listed.models[0];
    assert_eq!((first.slug.as_str(), first.parameters, first.container_bytes, first.context_tokens, first.tool_dialect.as_str()),
               ("Qwen/Qwen3-30B-A3B-Thinking-2507", Some(30_532_122_624), 61_347_210_115, 262_144, "json"));
    assert!(!first.fixture && listed.models[1].fixture);
    assert_eq!(models::line(first), "Qwen/Qwen3-30B-A3B-Thinking-2507  family llm, parameters 30.5B, size 61.3 GB, context 262144, \
                                     tools json, vision no, licence apache-2.0");
    protocol(hub.agent_models(&token).unwrap_err(), "not a JSON object");
    protocol(hub.agent_models(&token).unwrap_err(), "declared_context");
    protocol(hub.agent_models(&token).unwrap_err(), "somethingNew");
    protocol(hub.agent_models(&token).unwrap_err(), "containerBytes");
    protocol(hub.agent_models(&token).unwrap_err(), "total");
}

#[test]
fn an_error_is_said_with_its_code_and_message_and_a_poll_refused_as_invalid_grant_stops() {
    let refusal = json!({"error": "invalid_client", "message": "The client_id is not a known client."});
    let (url, _) = hub(vec![("/api/auth/device/code", vec![(400, refusal), (200, code())]),
                            ("/api/auth/device/token", vec![(400, json!({"error": "invalid_grant", "message": "The device code is not known."}))])]);
    let hub = client(&url);
    let said = hub.device_code().unwrap_err().to_string();
    assert!(said.contains("invalid_client") && said.contains("The client_id is not a known client."), "{said}");
    let mut pauses = 0;
    let stopped = login::wait(&hub, &hub.device_code().unwrap(), &mut |_| { pauses += 1; true }).unwrap_err().to_string();
    // one wait before the first poll, none after the refusal: the login stopped there
    assert!(stopped.contains("invalid_grant") && pauses == 1, "{stopped} after {pauses} pauses");
}
