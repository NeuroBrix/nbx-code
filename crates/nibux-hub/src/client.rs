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
    /// The instant the hub stored for the token (what whoami says too).
    pub expires_at: Expiry,
    pub scope: String,
    pub account: Account,
}

/// An instant as the hub writes it: RFC 3339 in UTC, always with milliseconds and `Z`
/// (`2026-12-31T15:06:46.357Z`), and nothing else.
#[derive(Debug, Clone, PartialEq)]
pub struct Expiry {
    /// As the hub wrote it.
    pub text: String,
    /// Seconds since 1970 (UTC), the milliseconds left out.
    pub seconds: u64,
}

impl Expiry {
    pub fn parse(text: &str) -> Option<Expiry> {
        let b = text.as_bytes();
        let shape = b.len() == 24 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':' && b[19] == b'.' && b[23] == b'Z'
            && [0..4, 5..7, 8..10, 11..13, 14..16, 17..19, 20..23].iter().all(|r| b[r.clone()].iter().all(u8::is_ascii_digit));
        if !shape {
            return None;
        }
        let n = |r: std::ops::Range<usize>| text[r].parse::<i64>().ok();
        let (y, m, d, h, min, sec) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let days_in = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        if !(1..=12).contains(&m) || d < 1 || d > days_in[(m - 1) as usize] || h > 23 || min > 59 || sec > 59 {
            return None;
        }
        // days since 1970 of the civil date (Howard Hinnant's algorithm)
        let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = y2.div_euclid(400);
        let yoe = y2 - era * 400;
        let doy = (153 * m2 + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        let seconds = u64::try_from(days * 86_400 + h * 3600 + min * 60 + sec).ok()?;
        Some(Expiry { text: text.to_string(), seconds })
    }
}

/// One model the coding agent may propose, with the fields the hub's schema gives and no other.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentModel {
    /// `org/name`.
    pub slug: String,
    pub family: String,
    /// The sum of tensor elements, when known.
    pub parameters: Option<u64>,
    /// The size of the `.nbx` file in bytes (the hub writes it as a string: 64 bits).
    pub container_bytes: u64,
    /// The window the engine serves.
    pub context_tokens: u64,
    /// The engine's parser of tool calls for its chat template (`json`, `xml`…).
    pub tool_dialect: String,
    pub vision: bool,
    pub license: Option<String>,
    pub nbx_version: String,
    /// The pinned commit of the model's source.
    pub revision: String,
    /// A staging fixture (absent in real data).
    pub fixture: bool,
}

/// The hub's list of the agent's models, and how many it counts.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentModels {
    pub models: Vec<AgentModel>,
    pub total: u64,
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

/// Who the hub says the token belongs to, and until when.
#[derive(Debug, Clone, PartialEq)]
pub struct WhoAmI {
    pub account: Account,
    pub expires_at: Expiry,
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

    pub(crate) fn call(&self, method: &str, path: &str, body: Option<&Value>, bearer: Option<&Token>) -> Result<Answer, HubError> {
        http::request(&self.address, &self.tls, method, path, body, bearer)
    }

    /// A `401` is the person's login gone (said with the hub's reason); another status but 200 is a refusal.
    pub(crate) fn accepted(&self, answer: Answer) -> Result<Value, HubError> {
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
        const WHAT: &str = "the device code";
        Ok(DeviceCode { device_code: text(&v, WHAT, "device_code")?, user_code: text(&v, WHAT, "user_code")?,
                        verification_uri: text(&v, WHAT, "verification_uri")?,
                        verification_uri_complete: Some(text(&v, WHAT, "verification_uri_complete")?),
                        expires_in: number(&v, WHAT, "expires_in")?, interval: number(&v, WHAT, "interval")? })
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
            // invalid_grant (an unknown or used code), and every other refusal, stop the login with the hub's words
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
        const WHAT: &str = "whoami";
        Ok(WhoAmI { account: account(&v["account"])?, expires_at: expiry(&v, WHAT)?, scope: text(&v, WHAT, "scope")? })
    }

    /// The token revoked on the hub (`POST /api/auth/device/revoke`).
    pub fn revoke(&self, token: &Token) -> Result<(), HubError> {
        let answer = self.call("POST", "/api/auth/device/revoke", Some(&json!({})), Some(token))?;
        match answer.status {
            204 => Ok(()),
            200 if answer.json() == json!({"revoked": true}) => Ok(()),
            200 => Err(missing("the revoke", "revoked: true")),
            _ => self.accepted(answer).map(|_| ()),
        }
    }

    /// The models the coding agent may propose (`GET /api/models?agent=1`): `{"models": [...], "total": n}`.
    pub fn agent_models(&self, token: &Token) -> Result<AgentModels, HubError> {
        let answer = self.call("GET", "/api/models?agent=1", None, Some(token))?;
        let v = self.accepted(answer)?;
        only(&v, "the model list", &["models", "total"])?;
        let list = v["models"].as_array().ok_or_else(|| missing("the model list", "models"))?;
        Ok(AgentModels { models: list.iter().map(agent_model).collect::<Result<_, _>>()?, total: number(&v, "the model list", "total")? })
    }
}

/// A body that must be a JSON object.
pub(crate) fn object(answer: Answer) -> Result<Value, HubError> {
    let v = answer.json();
    if v.is_object() { Ok(v) } else {
        Err(HubError::Protocol(format!("the hub's answer is not a JSON object: {:.200}", scrub(&crate::plain(&answer.text)))))
    }
}

pub(crate) fn missing(what: &str, key: &str) -> HubError {
    HubError::Protocol(format!("{what} the hub gave has no {key}"))
}

/// A refusal: the hub's `{error, message}` (nibux acts on `error`; `message` is shown), else the start of its body;
/// scrubbed.
pub(crate) fn refused(status: u16, answer: &Answer) -> HubError {
    let v = answer.json();
    let said = match (v["error"].as_str(), v["message"].as_str()) {
        (Some(error), Some(message)) => format!("{error}: {message}"),
        (Some(error), None) => error.to_string(),
        _ => answer.text.chars().take(200).collect(),
    };
    HubError::Refused { status, said: scrub(&crate::plain(&said)) }
}

/// A field that must be a text.
pub(crate) fn text(v: &Value, what: &str, key: &str) -> Result<String, HubError> {
    v[key].as_str().map(str::to_string).ok_or_else(|| missing(what, key))
}

/// A field that must be a whole number of 0 or more.
fn number(v: &Value, what: &str, key: &str) -> Result<u64, HubError> {
    v[key].as_u64().ok_or_else(|| missing(what, key))
}

/// `expires_at`, RFC 3339 UTC with milliseconds and `Z`.
fn expiry(v: &Value, what: &str) -> Result<Expiry, HubError> {
    v["expires_at"].as_str().and_then(Expiry::parse).ok_or_else(|| missing(what, "expires_at (RFC 3339 UTC, as 2026-12-31T15:06:46.357Z)"))
}

/// An object whose every key is one `known`: any other is said by name.
pub(crate) fn only(v: &Value, what: &str, known: &[&str]) -> Result<(), HubError> {
    let object = v.as_object().ok_or_else(|| HubError::Protocol(format!("{what} the hub gave is not a JSON object")))?;
    match object.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(HubError::Protocol(format!("{what} the hub gave has a field nibux does not know: {}", crate::plain(key)))),
        None => Ok(()),
    }
}

fn account(v: &Value) -> Result<Account, HubError> {
    Ok(Account { id: text(v, "the account", "id")?, display_name: text(v, "the account", "display_name")? })
}

/// One record of the agent's models: the schema's eleven fields (`fixture` only on staging data), no other.
fn agent_model(v: &Value) -> Result<AgentModel, HubError> {
    const WHAT: &str = "a model record";
    only(v, WHAT, &["slug", "family", "parameters", "containerBytes", "contextTokens", "toolDialect", "vision", "license", "nbxVersion",
                    "revision", "fixture"])?;
    let maybe = |key: &str, ok: bool| if ok { Ok(()) } else { Err(missing(WHAT, key)) };
    maybe("parameters", v["parameters"].is_null() || v["parameters"].is_u64())?;
    maybe("license", v["license"].is_null() || v["license"].is_string())?;
    maybe("vision", v["vision"].is_boolean())?;
    maybe("fixture", v.get("fixture").is_none_or(Value::is_boolean))?;
    let bytes = v["containerBytes"].as_str().and_then(|s| s.parse::<u64>().ok()).ok_or_else(|| missing(WHAT, "containerBytes (a string of digits)"))?;
    Ok(AgentModel { slug: text(v, WHAT, "slug")?, family: text(v, WHAT, "family")?, parameters: v["parameters"].as_u64(),
                    container_bytes: bytes, context_tokens: number(v, WHAT, "contextTokens")?, tool_dialect: text(v, WHAT, "toolDialect")?,
                    vision: v["vision"].as_bool().unwrap_or(false), license: v["license"].as_str().map(str::to_string),
                    nbx_version: text(v, WHAT, "nbxVersion")?, revision: text(v, WHAT, "revision")?,
                    fixture: v.get("fixture").and_then(Value::as_bool).unwrap_or(false) })
}

fn grant(v: &Value) -> Result<Grant, HubError> {
    const WHAT: &str = "the login";
    let token = Token::parse(&text(v, WHAT, "access_token")?).map_err(HubError::Protocol)?;
    if v["token_type"].as_str() != Some("Bearer") {
        return Err(missing(WHAT, "token_type \"Bearer\""));
    }
    Ok(Grant { token, expires_in: number(v, WHAT, "expires_in")?, expires_at: expiry(v, WHAT)?, scope: text(v, WHAT, "scope")?,
               account: account(&v["account"])? })
}
