//! The hub's endpoints as nibux calls them (RFC 8628 for the login): the device code, the token's poll, who is
//! logged in, the token revoked, the agent-capable models.
use crate::http::{self, Answer};
use crate::{scrub, HubError, Token, CLIENT_ID, SCOPE};
use nibux_tls::{Address, Tls};
use serde_json::{json, Value};

/// The hub at one address, reached with the session's anchors and proxies.
#[derive(Debug, Clone)]
pub struct Hub {
    address: Address,
    tls: Tls,
}

/// What the hub gives to start a login: the code the person types, where, and how often to ask.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceCode {
    /// The code nibux polls with (never shown: it is not the person's to type).
    pub device_code: String,
    /// The code the person types on the hub's page (`WDJB-MJHT`).
    pub user_code: String,
    pub verification_uri: String,
    /// The page with the code already in it, when the hub gives one.
    pub verification_uri_complete: Option<String>,
    /// Seconds before the code runs out.
    pub expires_in: u64,
    /// Seconds between two polls (RFC 8628: 5 when not said).
    pub interval: u64,
}

/// The person's account on the hub.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    pub display_name: String,
}

/// A login granted.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub token: Token,
    /// Seconds the token is valid for.
    pub expires_in: u64,
    pub scope: String,
    pub account: Account,
}

/// One poll's answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    /// The person has not confirmed the code yet.
    Pending,
    /// Asked too often: the interval grows by 5 s.
    SlowDown,
    Granted(Grant),
}

/// Who the hub says the token belongs to, and until when (`expires_at` as the hub writes it).
#[derive(Debug, Clone, PartialEq)]
pub struct WhoAmI {
    pub account: Account,
    pub expires_at: Value,
    pub scope: String,
}

impl Hub {
    /// The hub at `url` (`https://neurobrix.org`, or `http://` for a hub on this machine).
    pub fn new(url: &str, tls: Tls) -> Result<Hub, HubError> {
        let address = Address::parse(url).map_err(|e| HubError::Address(format!("hub_url: {e}")))?;
        Ok(Hub { address, tls })
    }

    /// The hub's address as the person writes it (`https://neurobrix.org`): its port only when it is not the scheme's
    /// own, its path when it has one.
    pub fn name(&self) -> String {
        http::name_of(&self.address)
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>, bearer: Option<&Token>) -> Result<Answer, HubError> {
        http::request(&self.address, &self.tls, method, path, body, bearer)
    }

    /// A `401` is the person's login gone (said with the hub's reason); another status but 200 is a refusal.
    fn accepted(&self, answer: Answer) -> Result<Value, HubError> {
        match answer.status {
            200 => object(answer),
            401 => {
                let why = answer.json()["error"].as_str().map(crate::plain).unwrap_or_else(|| "401".to_string());
                Err(HubError::LoginAgain { hub: self.name(), why: scrub(&why) })
            }
            status => Err(refused(status, &answer)),
        }
    }

    /// Asks for a code to log in with (`POST /api/auth/device/code`).
    pub fn device_code(&self) -> Result<DeviceCode, HubError> {
        let answer = self.call("POST", "/api/auth/device/code", Some(&json!({"client_id": CLIENT_ID, "scope": SCOPE})), None)?;
        let v = match answer.status {
            200 => object(answer)?,
            status => return Err(refused(status, &answer)),
        };
        let text = |key: &str| v[key].as_str().map(str::to_string).ok_or_else(|| missing("the device code", key));
        Ok(DeviceCode { device_code: text("device_code")?, user_code: text("user_code")?, verification_uri: text("verification_uri")?,
                        verification_uri_complete: v["verification_uri_complete"].as_str().map(str::to_string),
                        expires_in: v["expires_in"].as_u64().unwrap_or(900), interval: v["interval"].as_u64().unwrap_or(5) })
    }

    /// Asks once whether the code was confirmed (`POST /api/auth/device/token`).
    pub fn poll(&self, code: &DeviceCode) -> Result<Poll, HubError> {
        let body = json!({"grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": code.device_code,
                          "client_id": CLIENT_ID});
        let answer = self.call("POST", "/api/auth/device/token", Some(&body), None)?;
        if answer.status == 200 {
            return grant(&object(answer)?).map(Poll::Granted);
        }
        match answer.json()["error"].as_str() {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            Some("access_denied") => Err(HubError::Denied),
            Some("expired_token") => Err(HubError::CodeExpired),
            _ => Err(refused(answer.status, &answer)),
        }
    }

    /// Who the token belongs to (`GET /api/auth/whoami`).
    pub fn whoami(&self, token: &Token) -> Result<WhoAmI, HubError> {
        let answer = self.call("GET", "/api/auth/whoami", None, Some(token))?;
        let v = self.accepted(answer)?;
        Ok(WhoAmI { account: account(&v["account"])?, expires_at: v["expires_at"].clone(),
                    scope: v["scope"].as_str().unwrap_or_default().to_string() })
    }

    /// The token revoked on the hub (`POST /api/auth/device/revoke`).
    pub fn revoke(&self, token: &Token) -> Result<(), HubError> {
        let answer = self.call("POST", "/api/auth/device/revoke", Some(&json!({})), Some(token))?;
        match answer.status {
            200 | 204 => Ok(()),
            _ => self.accepted(answer).map(|_| ()),
        }
    }

    /// The models the coding agent may propose (`GET /api/models?agent=1`), each record as the hub gives it.
    pub fn agent_models(&self, token: &Token) -> Result<Vec<Value>, HubError> {
        let answer = self.call("GET", "/api/models?agent=1", None, Some(token))?;
        if answer.status != 200 {
            return self.accepted(answer).map(|_| Vec::new());
        }
        let v = answer.json();
        let list = if v.is_array() { &v } else { ["models", "data"].iter().map(|k| &v[k]).find(|l| l.is_array()).unwrap_or(&Value::Null) };
        list.as_array().cloned().ok_or_else(|| HubError::Protocol(format!("the hub's model list is not a list: {:.200}",
                                                                          scrub(&crate::plain(&answer.text)))))
    }
}

/// A body that must be a JSON object.
fn object(answer: Answer) -> Result<Value, HubError> {
    let v = answer.json();
    if v.is_object() { Ok(v) } else {
        Err(HubError::Protocol(format!("the hub's answer is not a JSON object: {:.200}", scrub(&crate::plain(&answer.text)))))
    }
}

fn missing(what: &str, key: &str) -> HubError {
    HubError::Protocol(format!("{what} the hub gave has no {key}"))
}

/// A refusal: the hub's `error` and `error_description` when it gives them, else the start of its body; scrubbed.
fn refused(status: u16, answer: &Answer) -> HubError {
    let v = answer.json();
    let said = match (v["error"].as_str(), v["error_description"].as_str()) {
        (Some(error), Some(description)) => format!("{error}: {description}"),
        (Some(error), None) => error.to_string(),
        _ => answer.text.chars().take(200).collect(),
    };
    HubError::Refused { status, said: scrub(&crate::plain(&said)) }
}

fn account(v: &Value) -> Result<Account, HubError> {
    let id = match &v["id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(missing("the account", "id")),
    };
    let display_name = v["display_name"].as_str().ok_or_else(|| missing("the account", "display_name"))?.to_string();
    Ok(Account { id, display_name })
}

fn grant(v: &Value) -> Result<Grant, HubError> {
    let token = v["access_token"].as_str().ok_or_else(|| missing("the login", "access_token"))?;
    let token = Token::parse(token).map_err(HubError::Protocol)?;
    if !v["token_type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("bearer")) {
        return Err(HubError::Protocol("the hub's token is not a Bearer token".to_string()));
    }
    Ok(Grant { token, expires_in: v["expires_in"].as_u64().ok_or_else(|| missing("the login", "expires_in"))?,
               scope: v["scope"].as_str().unwrap_or_default().to_string(), account: account(&v["account"])? })
}
