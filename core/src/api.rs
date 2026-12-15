//! Read-only client for the Cloudflare API: which named Tunnels the account has,
//! their health, and the hostnames they publish.
//!
//! The token is passed per call and never stored, logged or put in an error message.
//! Since 2026-10-05 the tunnel list no longer carries `connections`: health comes from
//! the tunnel's own `status` field.

use std::time::Duration;

use serde::Deserialize;

const BASE: &str = "https://api.cloudflare.com/client/v4";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ApiError {
    #[error("no API token")]
    NoToken,
    #[error("no account selected")]
    NoAccount,
    #[error("Cloudflare unreachable: {0}")]
    Unreachable(String),
    /// HTTP status, the permission that the step most likely needs, and what Cloudflare answered.
    #[error("token rejected (HTTP {0}): needs {1}{suffix}", suffix = reason_suffix(.2))]
    Unauthorized(u16, &'static str, String),
    #[error("Cloudflare error: {0}")]
    Api(String),
    #[error("unexpected response: {0}")]
    BadResponse(String),
}

fn reason_suffix(reason: &str) -> String {
    if reason.is_empty() {
        String::new()
    } else {
        format!("; Cloudflare says: {reason}")
    }
}

/// What Cloudflare wrote in the error list of a refused request, shortened. It never contains
/// the token.
fn refusal_reason(body: &str) -> String {
    let Ok(envelope) = serde_json::from_str::<Envelope<serde_json::Value>>(body) else {
        return String::new();
    };
    let text = envelope
        .errors
        .iter()
        .map(|e| format!("{} (code {})", e.message.trim(), e.code))
        .collect::<Vec<_>>()
        .join("; ");
    text.chars().take(300).collect()
}

/// The token permission that a refused request most likely lacked, named as in Cloudflare's
/// dashboard. Empty when the path says nothing.
fn permission_for(path: &str) -> &'static str {
    if path.contains("/access/") {
        "Account · Access · Edit"
    } else if path.contains("/cfd_tunnel") {
        "Account · Cloudflare One Connector: cloudflared · Edit"
    } else if path.contains("/dns_records") {
        "Zone · DNS · Edit"
    } else if path.starts_with("/zones") {
        "Zone · Zone · Read"
    } else if path.starts_with("/accounts?") || path == "/accounts" {
        "Account · Account Settings · Read"
    } else {
        ""
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub name: String,
}

/// Health reported by Cloudflare for a named Tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Healthy,
    Degraded,
    Down,
    /// Created, never connected.
    Inactive,
    Unknown,
}

impl Health {
    fn parse(raw: &str) -> Self {
        match raw {
            "healthy" => Self::Healthy,
            "degraded" => Self::Degraded,
            "down" => Self::Down,
            "inactive" => Self::Inactive,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTunnel {
    pub id: String,
    pub name: String,
    pub health: Health,
    /// Whether its configuration lives in Cloudflare (dashboard-managed) or in a local file.
    pub remotely_managed: bool,
    pub created_at: String,
}

/// One published route of a remotely-managed Tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// Empty for the catch-all rule.
    pub hostname: String,
    pub service: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ApiMessage>,
    result: Option<T>,
}

#[derive(Deserialize)]
struct ApiMessage {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct RawAccount {
    id: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct RawTunnel {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    remote_config: bool,
    #[serde(default)]
    created_at: String,
}

#[derive(Deserialize)]
struct RawConfiguration {
    #[serde(default)]
    config: Option<RawConfig>,
}

#[derive(Deserialize)]
struct RawConfig {
    #[serde(default)]
    ingress: Vec<RawIngress>,
}

#[derive(Deserialize)]
struct RawIngress {
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    service: String,
}

fn open<T: for<'de> Deserialize<'de>>(body: &str) -> Result<T, ApiError> {
    let envelope: Envelope<T> =
        serde_json::from_str(body).map_err(|e| ApiError::BadResponse(e.to_string()))?;
    if !envelope.success {
        let detail = envelope
            .errors
            .iter()
            .map(|e| format!("{} (code {})", e.message, e.code))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ApiError::Api(if detail.is_empty() {
            "unknown error".into()
        } else {
            detail
        }));
    }
    envelope
        .result
        .ok_or_else(|| ApiError::BadResponse("no result".into()))
}

pub fn parse_accounts(body: &str) -> Result<Vec<Account>, ApiError> {
    Ok(open::<Vec<RawAccount>>(body)?
        .into_iter()
        .map(|a| Account {
            id: a.id,
            name: a.name,
        })
        .collect())
}

pub fn parse_tunnels(body: &str) -> Result<Vec<RemoteTunnel>, ApiError> {
    Ok(open::<Vec<RawTunnel>>(body)?
        .into_iter()
        .map(|t| RemoteTunnel {
            health: Health::parse(&t.status),
            id: t.id,
            name: t.name,
            remotely_managed: t.remote_config,
            created_at: t.created_at,
        })
        .collect())
}

pub fn parse_routes(body: &str) -> Result<Vec<Route>, ApiError> {
    let configuration: RawConfiguration = open(body)?;
    Ok(configuration
        .config
        .map(|c| c.ingress)
        .unwrap_or_default()
        .into_iter()
        .map(|r| Route {
            hostname: r.hostname,
            service: r.service,
        })
        .collect())
}

/// An account or tunnel id goes into a URL path: only hex digits and dashes are allowed.
fn safe_id(id: &str) -> Result<&str, ApiError> {
    if id.is_empty() {
        return Err(ApiError::NoAccount);
    }
    if id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        Ok(id)
    } else {
        Err(ApiError::BadResponse("malformed id".into()))
    }
}

pub struct Client {
    agent: ureq::Agent,
    base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

/// A request with its JSON body, if any.
enum Call<'a> {
    Get,
    Delete,
    Post(&'a serde_json::Value),
    Put(&'a serde_json::Value),
}

/// HTTP status and body of an answer that is not a 401/403.
struct Answer {
    status: u16,
    body: String,
}

#[derive(Deserialize)]
struct RawId {
    id: String,
}

#[derive(Deserialize)]
struct RawZone {
    id: String,
    #[serde(default)]
    name: String,
}

/// A DNS zone of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    pub id: String,
    pub name: String,
}

pub fn parse_zones(body: &str) -> Result<Vec<Zone>, ApiError> {
    Ok(open::<Vec<RawZone>>(body)?
        .into_iter()
        .map(|z| Zone {
            id: z.id,
            name: z.name,
        })
        .collect())
}

/// The zone that owns `hostname`: the longest zone name that is the hostname or one of its parents.
pub fn pick_zone<'a>(hostname: &str, zones: &'a [Zone]) -> Option<&'a Zone> {
    zones
        .iter()
        .filter(|z| hostname == z.name || hostname.ends_with(&format!(".{}", z.name)))
        .max_by_key(|z| z.name.len())
}

#[derive(Deserialize)]
struct RawRecord {
    id: String,
    #[serde(default)]
    content: String,
}

/// Id of the record whose content is exactly `content` (a Tunnel's `<id>.cfargotunnel.com`):
/// a record that merely shares the name is somebody else's and is never returned.
pub fn find_record(body: &str, content: &str) -> Result<Option<String>, ApiError> {
    Ok(open::<Vec<RawRecord>>(body)?
        .into_iter()
        .find(|r| r.content == content)
        .map(|r| r.id))
}

/// The `id` of the object a create call returned.
pub fn parse_created_id(body: &str) -> Result<String, ApiError> {
    Ok(open::<RawId>(body)?.id)
}

/// What an Access policy `include` rule looks like for one allowed address:
/// `*@x.fr` and `@x.fr` mean the whole domain, anything else is one email.
fn access_rule(mail: &str) -> serde_json::Value {
    match mail.strip_prefix("*@").or_else(|| mail.strip_prefix('@')) {
        Some(domain) => serde_json::json!({ "email_domain": { "domain": domain } }),
        None => serde_json::json!({ "email": { "email": mail } }),
    }
}

/// A self-hosted Access application for `hostname`, with one Allow policy for `mails`.
fn access_body(name: &str, hostname: &str, mails: &[String]) -> serde_json::Value {
    serde_json::json!({
        "type": "self_hosted",
        "name": name,
        "domain": hostname,
        "session_duration": "24h",
        "policies": [{
            "name": "Tunnelbar",
            "decision": "allow",
            "include": mails.iter().map(|m| access_rule(m)).collect::<Vec<_>>(),
        }],
    })
}

pub fn parse_run_token(body: &str) -> Result<String, ApiError> {
    open::<String>(body)
}

impl Client {
    pub fn new() -> Self {
        Self::with_base(BASE)
    }

    /// A different API root: tests point it at a local fake server.
    pub fn with_base(base: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    fn call(&self, token: &str, path: &str, call: Call) -> Result<Answer, ApiError> {
        if token.trim().is_empty() {
            return Err(ApiError::NoToken);
        }
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", token.trim());
        let sent = match call {
            Call::Get => self.agent.get(&url).header("Authorization", &auth).call(),
            Call::Delete => self
                .agent
                .delete(&url)
                .header("Authorization", &auth)
                .call(),
            Call::Post(body) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .send_json(body),
            Call::Put(body) => self
                .agent
                .put(&url)
                .header("Authorization", &auth)
                .send_json(body),
        };
        // The ureq error text names the URL, never the headers.
        let mut response = sent.map_err(|e| ApiError::Unreachable(e.to_string()))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| ApiError::Unreachable(e.to_string()))?;
        // A 401/403 still carries a JSON envelope, but the status is the clearer message.
        if status == 401 || status == 403 {
            return Err(ApiError::Unauthorized(
                status,
                permission_for(path),
                refusal_reason(&body),
            ));
        }
        Ok(Answer { status, body })
    }

    fn get(&self, token: &str, path: &str) -> Result<String, ApiError> {
        Ok(self.call(token, path, Call::Get)?.body)
    }

    pub fn accounts(&self, token: &str) -> Result<Vec<Account>, ApiError> {
        parse_accounts(&self.get(token, "/accounts?per_page=50")?)
    }

    pub fn tunnels(&self, token: &str, account: &str) -> Result<Vec<RemoteTunnel>, ApiError> {
        let account = safe_id(account)?;
        parse_tunnels(&self.get(
            token,
            &format!("/accounts/{account}/cfd_tunnel?is_deleted=false&per_page=100"),
        )?)
    }

    /// Only remotely-managed Tunnels have routes stored in Cloudflare.
    pub fn routes(&self, token: &str, account: &str, tunnel: &str) -> Result<Vec<Route>, ApiError> {
        let (account, tunnel) = (safe_id(account)?, safe_id(tunnel)?);
        parse_routes(&self.get(
            token,
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}/configurations"),
        )?)
    }

    /// DNS zones of the account (needs the Zone · Zone · Read permission).
    pub fn zones(&self, token: &str, account: &str) -> Result<Vec<Zone>, ApiError> {
        let account = safe_id(account)?;
        parse_zones(&self.get(token, &format!("/zones?account.id={account}&per_page=50"))?)
    }

    /// The domain name of one zone (`example.com`). Needs the Zone · Zone · Read permission.
    pub fn zone_name(&self, token: &str, zone: &str) -> Result<String, ApiError> {
        let zone = safe_id(zone)?;
        Ok(open::<RawZone>(&self.get(token, &format!("/zones/{zone}"))?)?.name)
    }

    /// Creates a remotely-managed Tunnel; returns its id.
    pub fn create_tunnel(
        &self,
        token: &str,
        account: &str,
        name: &str,
    ) -> Result<String, ApiError> {
        let account = safe_id(account)?;
        let body = serde_json::json!({ "name": name, "config_src": "cloudflare" });
        parse_created_id(
            &self
                .call(
                    token,
                    &format!("/accounts/{account}/cfd_tunnel"),
                    Call::Post(&body),
                )?
                .body,
        )
    }

    /// The token `cloudflared` needs to run the Tunnel. A secret: pass it by environment only.
    pub fn run_token(&self, token: &str, account: &str, tunnel: &str) -> Result<String, ApiError> {
        let (account, tunnel) = (safe_id(account)?, safe_id(tunnel)?);
        parse_run_token(&self.get(
            token,
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}/token"),
        )?)
    }

    /// Publishes `hostname` → `service`; anything else answers 404.
    pub fn put_config(
        &self,
        token: &str,
        account: &str,
        tunnel: &str,
        hostname: &str,
        service: &str,
    ) -> Result<(), ApiError> {
        let (account, tunnel) = (safe_id(account)?, safe_id(tunnel)?);
        let body = serde_json::json!({ "config": { "ingress": [
            { "hostname": hostname, "service": service },
            { "service": "http_status:404" }
        ]}});
        let answer = self.call(
            token,
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}/configurations"),
            Call::Put(&body),
        )?;
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }

    /// Proxied CNAME `hostname` → `<tunnel>.cfargotunnel.com`; returns the record id.
    pub fn create_dns(
        &self,
        token: &str,
        zone: &str,
        hostname: &str,
        tunnel: &str,
    ) -> Result<String, ApiError> {
        let (zone, tunnel) = (safe_id(zone)?, safe_id(tunnel)?);
        let body = serde_json::json!({
            "type": "CNAME",
            "name": hostname,
            "content": format!("{tunnel}.cfargotunnel.com"),
            "proxied": true,
            "comment": "Created by Tunnelbar",
        });
        parse_created_id(
            &self
                .call(
                    token,
                    &format!("/zones/{zone}/dns_records"),
                    Call::Post(&body),
                )?
                .body,
        )
    }

    /// The CNAME `hostname` → `content`, if it exists. `hostname` must already be validated.
    pub fn find_dns(
        &self,
        token: &str,
        zone: &str,
        hostname: &str,
        content: &str,
    ) -> Result<Option<String>, ApiError> {
        let zone = safe_id(zone)?;
        if !crate::spec::valid_hostname(hostname) {
            return Err(ApiError::BadResponse("malformed hostname".into()));
        }
        find_record(
            &self.get(
                token,
                &format!("/zones/{zone}/dns_records?type=CNAME&name={hostname}"),
            )?,
            content,
        )
    }

    /// Already gone (404) counts as deleted, so a retry after a partial failure works.
    pub fn delete_dns(&self, token: &str, zone: &str, record: &str) -> Result<(), ApiError> {
        let (zone, record) = (safe_id(zone)?, safe_id(record)?);
        let answer = self.call(
            token,
            &format!("/zones/{zone}/dns_records/{record}"),
            Call::Delete,
        )?;
        if answer.status == 404 {
            return Ok(());
        }
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }

    /// Puts an Access application in front of `hostname`: only `mails` get through, after
    /// Cloudflare's own sign-in. Account-wide (no zone needed). Returns the application id.
    /// Needs the Access · Edit permission (category Cloudflare One / Zero Trust).
    pub fn create_access_app(
        &self,
        token: &str,
        account: &str,
        name: &str,
        hostname: &str,
        mails: &[String],
    ) -> Result<String, ApiError> {
        let account = safe_id(account)?;
        Self::check_access_input(hostname, mails)?;
        let body = access_body(name, hostname, mails);
        parse_created_id(
            &self
                .call(
                    token,
                    &format!("/accounts/{account}/access/apps"),
                    Call::Post(&body),
                )?
                .body,
        )
    }

    /// Replaces the allowed emails of an existing Access application.
    pub fn update_access_app(
        &self,
        token: &str,
        account: &str,
        app: &str,
        name: &str,
        hostname: &str,
        mails: &[String],
    ) -> Result<(), ApiError> {
        let (account, app) = (safe_id(account)?, safe_id(app)?);
        Self::check_access_input(hostname, mails)?;
        let body = access_body(name, hostname, mails);
        let answer = self.call(
            token,
            &format!("/accounts/{account}/access/apps/{app}"),
            Call::Put(&body),
        )?;
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }

    /// Already gone (404) counts as deleted.
    pub fn delete_access_app(&self, token: &str, account: &str, app: &str) -> Result<(), ApiError> {
        let (account, app) = (safe_id(account)?, safe_id(app)?);
        let answer = self.call(
            token,
            &format!("/accounts/{account}/access/apps/{app}"),
            Call::Delete,
        )?;
        if answer.status == 404 {
            return Ok(());
        }
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }

    /// An application with no allowed email would either fail or, worse, protect nothing.
    fn check_access_input(hostname: &str, mails: &[String]) -> Result<(), ApiError> {
        if !crate::spec::valid_hostname(hostname) {
            return Err(ApiError::BadResponse("malformed hostname".into()));
        }
        if mails.is_empty() || !mails.iter().all(|m| crate::spec::valid_mail(m)) {
            return Err(ApiError::BadResponse("malformed email".into()));
        }
        Ok(())
    }

    /// Drops the connections Cloudflare still holds, which would block the deletion.
    pub fn clean_connections(
        &self,
        token: &str,
        account: &str,
        tunnel: &str,
    ) -> Result<(), ApiError> {
        let (account, tunnel) = (safe_id(account)?, safe_id(tunnel)?);
        let answer = self.call(
            token,
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}/connections"),
            Call::Delete,
        )?;
        if answer.status == 404 {
            return Ok(());
        }
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }

    /// Already gone (404) counts as deleted.
    pub fn delete_tunnel(&self, token: &str, account: &str, tunnel: &str) -> Result<(), ApiError> {
        let (account, tunnel) = (safe_id(account)?, safe_id(tunnel)?);
        let answer = self.call(
            token,
            &format!("/accounts/{account}/cfd_tunnel/{tunnel}"),
            Call::Delete,
        )?;
        if answer.status == 404 {
            return Ok(());
        }
        open::<serde_json::Value>(&answer.body).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn access_rules_tell_one_email_from_a_domain() {
        let body = access_body(
            "web",
            "a.example.com",
            &["me@x.fr".into(), "*@y.fr".into(), "@z.fr".into()],
        );
        assert_eq!(body["domain"], "a.example.com");
        assert_eq!(body["policies"][0]["decision"], "allow");
        let include = &body["policies"][0]["include"];
        assert_eq!(include[0]["email"]["email"], "me@x.fr");
        assert_eq!(include[1]["email_domain"]["domain"], "y.fr");
        assert_eq!(include[2]["email_domain"]["domain"], "z.fr");
    }

    use super::*;

    #[test]
    fn parses_tunnels_and_health() {
        let body = r#"{"success":true,"errors":[],"messages":[],"result":[
            {"id":"a1b2","name":"multica","status":"healthy","remote_config":true,"created_at":"2026-12-01T10:00:00Z"},
            {"id":"c3d4","name":"old","status":"inactive","remote_config":false,"created_at":"2026-01-01T00:00:00Z"},
            {"id":"e5f6","name":"weird","status":"something-new"}
        ]}"#;
        let tunnels = parse_tunnels(body).unwrap();
        assert_eq!(tunnels.len(), 3);
        assert_eq!(tunnels[0].health, Health::Healthy);
        assert!(tunnels[0].remotely_managed);
        assert_eq!(tunnels[1].health, Health::Inactive);
        assert!(!tunnels[1].remotely_managed);
        assert_eq!(tunnels[2].health, Health::Unknown);
    }

    #[test]
    fn a_refusal_carries_what_cloudflare_wrote() {
        let body =
            r#"{"success":false,"errors":[{"code":10000,"message":"Zero Trust is not enabled"}]}"#;
        assert_eq!(
            refusal_reason(body),
            "Zero Trust is not enabled (code 10000)"
        );
        assert_eq!(refusal_reason("<html>Forbidden</html>"), "");
        assert_eq!(refusal_reason(r#"{"success":false,"errors":[]}"#), "");
    }

    #[test]
    fn api_errors_surface_the_message() {
        let body = r#"{"success":false,"errors":[{"code":9109,"message":"Invalid access token"}],"result":null}"#;
        assert_eq!(
            parse_tunnels(body),
            Err(ApiError::Api("Invalid access token (code 9109)".into()))
        );
    }

    #[test]
    fn parses_routes_and_tolerates_a_missing_config() {
        let body = r#"{"success":true,"result":{"config":{"ingress":[
            {"hostname":"multica.example.com","service":"http://localhost:13000"},
            {"service":"http_status:404"}]}}}"#;
        let routes = parse_routes(body).unwrap();
        assert_eq!(routes[0].hostname, "multica.example.com");
        assert_eq!(
            routes[1],
            Route {
                hostname: String::new(),
                service: "http_status:404".into()
            }
        );
        assert_eq!(
            parse_routes(r#"{"success":true,"result":{"config":null}}"#).unwrap(),
            []
        );
    }

    #[test]
    fn parses_accounts() {
        let body = r#"{"success":true,"result":[{"id":"abc123","name":"Perso"}]}"#;
        assert_eq!(
            parse_accounts(body).unwrap(),
            [Account {
                id: "abc123".into(),
                name: "Perso".into()
            }]
        );
    }

    #[test]
    fn ids_cannot_escape_the_url_path() {
        assert!(safe_id("abc-123").is_ok());
        assert_eq!(safe_id(""), Err(ApiError::NoAccount));
        assert!(safe_id("../../user").is_err());
        assert!(safe_id("a/b").is_err());
    }

    #[test]
    fn no_token_means_no_request() {
        assert_eq!(Client::new().accounts("  "), Err(ApiError::NoToken));
    }
}
