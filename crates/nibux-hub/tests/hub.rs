//! The hub's client against a fake hub on 127.0.0.1 (`fake`): the device login (RFC 8628), who is logged in, the token
//! revoked, a login gone, the agent-capable models.
mod fake;

use fake::{code, error, granted, hub, TOKEN};
use nibux_hub::{login, models, scrub, Hub, HubError, Poll, Token};
use nibux_tls::Tls;
use serde_json::json;
use std::time::Duration;

fn client(url: &str) -> Hub {
    Hub::new(url, Tls::default()).unwrap()
}

/// The login's wait with the pauses recorded instead of slept.
fn waited(hub: &Hub, interval: u64) -> (Result<nibux_hub::Grant, HubError>, Vec<u64>) {
    let device = hub.device_code().unwrap();
    assert_eq!(device.interval, interval);
    let mut pauses = Vec::new();
    let got = login::wait(hub, &device, &mut |d: Duration| { pauses.push(d.as_secs()); true });
    (got, pauses)
}

#[test]
fn the_code_is_asked_for_as_nibux_with_its_scope_and_read_whole() {
    let (url, seen) = hub(vec![("/api/auth/device/code", vec![(200, code(5))])]);
    let device = client(&url).device_code().unwrap();
    assert_eq!((device.user_code.as_str(), device.verification_uri.as_str()), ("WDJB-MJHT", "https://hub.example/device"));
    assert_eq!(device.verification_uri_complete.as_deref(), Some("https://hub.example/device?user_code=WDJB-MJHT"));
    assert_eq!((device.expires_in, device.interval), (900, 5));
    let asked = seen.recv().unwrap();
    assert_eq!((asked.method.as_str(), asked.authorization), ("POST", None));
    assert_eq!(asked.body, json!({"client_id": "nibux", "scope": "models:read agent"}));
}

#[test]
fn a_pending_login_is_polled_at_the_interval_until_it_is_granted() {
    let (url, seen) = hub(vec![("/api/auth/device/code", vec![(200, code(2))]),
                               ("/api/auth/device/token", vec![error("authorization_pending"), error("authorization_pending"), (200, granted())])]);
    let (got, pauses) = waited(&client(&url), 2);
    let grant = got.unwrap();
    assert_eq!(pauses, [2, 2, 2]);
    assert_eq!((grant.token.secret(), grant.expires_in, grant.account.display_name.as_str()), (TOKEN, 2_592_000, "Ana"));
    assert_eq!(grant.account.id, "acc-7");
    let polls: Vec<_> = seen.try_iter().filter(|s| s.path == "/api/auth/device/token").collect();
    assert_eq!(polls.len(), 3);
    assert_eq!(polls[0].body, json!({"grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": "dev-code-1",
                                     "client_id": "nibux"}));
}

#[test]
fn slow_down_raises_the_interval_by_five_seconds_for_every_later_poll() {
    let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code(5))]),
                            ("/api/auth/device/token", vec![error("authorization_pending"), error("slow_down"), error("authorization_pending"),
                                                            error("slow_down"), (200, granted())])]);
    let (got, pauses) = waited(&client(&url), 5);
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(pauses, [5, 5, 10, 10, 15]);
}

#[test]
fn a_hub_interval_of_zero_or_an_hour_is_kept_within_one_second_and_a_minute() {
    for (said, taken) in [(0, 1), (3600, 60)] {
        let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code(said))]), ("/api/auth/device/token", vec![(200, granted())])]);
        let (_, pauses) = waited(&client(&url), said);
        assert_eq!(pauses, [taken], "the hub said {said}");
    }
}

#[test]
fn a_refused_or_expired_code_ends_the_login_by_name() {
    for (answer, want) in [("access_denied", HubError::Denied), ("expired_token", HubError::CodeExpired)] {
        let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code(1))]),
                                ("/api/auth/device/token", vec![error("authorization_pending"), error(answer)])]);
        let (got, _) = waited(&client(&url), 1);
        assert_eq!(got.unwrap_err(), want, "{answer}");
    }
    assert!(HubError::Denied.to_string().contains("refused"), "{}", HubError::Denied);
    assert!(HubError::CodeExpired.to_string().contains("nibux login"), "{}", HubError::CodeExpired);
}

#[test]
fn a_code_never_confirmed_runs_out_by_its_own_lifetime_and_a_stop_polls_no_more() {
    let pending: Vec<_> = (0..20).map(|_| error("authorization_pending")).collect();
    let mut short = code(5);
    short["expires_in"] = json!(12);
    let (url, seen) = hub(vec![("/api/auth/device/code", vec![(200, short)]), ("/api/auth/device/token", pending)]);
    let (got, pauses) = waited(&client(&url), 5);
    assert_eq!((got.unwrap_err(), pauses), (HubError::CodeExpired, vec![5, 5, 5]));
    assert_eq!(seen.try_iter().filter(|s| s.path == "/api/auth/device/token").count(), 3);
    let (url, seen) = hub(vec![("/api/auth/device/code", vec![(200, code(5))])]);
    let hub = client(&url);
    let device = hub.device_code().unwrap();
    assert_eq!(login::wait(&hub, &device, &mut |_| false).unwrap_err(), HubError::Stopped);
    assert_eq!(seen.try_iter().count(), 1, "only the code was asked for");
}

#[test]
fn whoami_and_revoke_send_the_token_as_a_bearer() {
    let token = Token::parse(TOKEN).unwrap();
    let who = json!({"account": {"id": "acc-7", "display_name": "Ana"}, "expires_at": "2026-12-31T10:00:00Z", "scope": "models:read agent"});
    let (url, seen) = hub(vec![("/api/auth/whoami", vec![(200, who)]), ("/api/auth/device/revoke", vec![(200, json!({"revoked": true}))])]);
    let hub = client(&url);
    let me = hub.whoami(&token).unwrap();
    assert_eq!((me.account.display_name.as_str(), me.expires_at.as_str(), me.scope.as_str()),
               ("Ana", Some("2026-12-31T10:00:00Z"), "models:read agent"));
    hub.revoke(&token).unwrap();
    let asked: Vec<_> = seen.try_iter().collect();
    assert_eq!(asked.iter().map(|s| (s.method.as_str(), s.path.as_str())).collect::<Vec<_>>(),
               [("GET", "/api/auth/whoami"), ("POST", "/api/auth/device/revoke")]);
    assert!(asked.iter().all(|s| s.authorization.as_deref() == Some(&format!("Bearer {TOKEN}"))), "{asked:?}");
}

#[test]
fn a_login_the_hub_no_longer_accepts_says_to_log_in_again_by_name() {
    let token = Token::parse(TOKEN).unwrap();
    for reason in ["token_expired", "invalid_token"] {
        let gone = || vec![(401, json!({"error": reason}))];
        let (url, _) = hub(vec![("/api/auth/whoami", gone()), ("/api/models?agent=1", gone()), ("/api/auth/device/revoke", gone())]);
        let hub = client(&url);
        for e in [hub.whoami(&token).unwrap_err(), hub.agent_models(&token).unwrap_err(), hub.revoke(&token).unwrap_err()] {
            assert!(matches!(&e, HubError::LoginAgain { why, .. } if why == reason), "{e:?}");
            let said = e.to_string();
            assert!(said.contains("log in again") && said.contains("nibux login") && said.contains(reason), "{said}");
            assert!(!said.contains(TOKEN), "{said}");
        }
    }
}

#[test]
fn the_agent_models_are_listed_as_the_hub_gives_them_and_each_said_on_one_line() {
    let token = Token::parse(TOKEN).unwrap();
    let qwen = json!({"slug": "qwen/qwen3-coder-7b", "family": "qwen3", "parameter_count": 7_600_000_000u64, "container_size": 15_200_000_000u64,
                      "declared_context": 32768, "tool_dialect": "hermes", "vision": false, "licence": "apache-2.0",
                      "container_version": "1.2.0", "something_new": {"kept": true}});
    let bare = json!({"slug": "org/bare"});
    let (url, seen) = hub(vec![("/api/models?agent=1", vec![(200, json!([qwen.clone(), bare.clone()])), (200, json!({"models": [bare.clone()]}))])]);
    let hub = client(&url);
    assert_eq!(hub.agent_models(&token).unwrap(), [qwen.clone(), bare.clone()], "every field kept, an unknown one too");
    assert_eq!(hub.agent_models(&token).unwrap(), std::slice::from_ref(&bare), "a list under `models`");
    let asked = seen.recv().unwrap();
    assert_eq!((asked.method.as_str(), asked.authorization), ("GET", Some(format!("Bearer {TOKEN}"))));
    assert_eq!(models::line(&qwen), "qwen/qwen3-coder-7b  family qwen3, parameters 7.6B, size 15.2 GB, context 32768, tools hermes, \
                                     vision no, licence apache-2.0, version 1.2.0");
    assert_eq!(models::line(&bare), "org/bare");
}

#[test]
fn what_the_hub_says_back_is_shown_without_the_token() {
    let token = Token::parse(TOKEN).unwrap();
    let echo = json!({"error": "server_error", "error_description": format!("bad header Bearer {TOKEN}\u{1b}[2J")});
    let (url, _) = hub(vec![("/api/auth/whoami", vec![(500, echo)])]);
    let said = client(&url).whoami(&token).unwrap_err().to_string();
    assert!(said.contains("500") && said.contains("server_error") && said.contains("nbxu_…cdef"), "{said}");
    assert!(!said.contains(TOKEN) && !said.contains('\u{1b}'), "{said}");
    assert_eq!(format!("{token:?} {token}"), "Token(nbxu_…cdef) nbxu_…cdef");
    assert_eq!(scrub(&format!("a {TOKEN}, b nbxu_ c")), "a nbxu_…cdef, b nbxu_ c");
}

#[test]
fn a_token_that_could_break_a_header_or_is_not_the_hubs_is_refused() {
    for bad in ["nbxu_", "nbx_0123abcd", "nbxu_12\r\nX-Evil: 1", "nbxu_ab cd", "sk-0123"] {
        assert!(Token::parse(bad).is_err(), "{bad:?}");
    }
    let (url, _) = hub(vec![("/api/auth/device/code", vec![(200, code(1))]),
                            ("/api/auth/device/token", vec![(200, json!({"access_token": "nbxu_1\r\nX: y", "token_type": "Bearer",
                                                                         "expires_in": 60, "account": {"id": "a", "display_name": "A"}}))])]);
    let (got, _) = waited(&client(&url), 1);
    assert!(matches!(got, Err(HubError::Protocol(_))), "{got:?}");
}

#[test]
fn a_hub_that_cannot_be_reached_is_said_with_its_address() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", free.local_addr().unwrap().port());
    drop(free);
    let e = client(&url).device_code().unwrap_err();
    assert!(matches!(&e, HubError::Unreached { hub, .. } if *hub == url), "{e:?}");
    assert!(Hub::new("ftp://hub.example", Tls::default()).unwrap_err().to_string().contains("hub_url"));
    assert_eq!(Poll::Pending, Poll::Pending);
}
