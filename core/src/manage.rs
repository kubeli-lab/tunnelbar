//! Managed Tunnels: create one in the Cloudflare account (tunnel, published hostname, DNS record)
//! and delete it, from the saved spec alone. Every step that can fail halfway is undone or retryable.

use crate::api::{ApiError, Client, pick_zone};
use crate::spec::{Kind, Remote, TunnelSpec};

/// Creates the Tunnel, publishes `hostname` → `service`, adds the DNS record.
/// `zone`: the zone id when it is already known (the login certificate is bound to one zone);
/// otherwise it is looked up among the account's zones. A hostname outside a known zone fails at
/// the DNS step, and the Tunnel is deleted again.
/// If a later step fails, what was already created is deleted: nothing is left behind.
pub fn create(
    client: &Client,
    token: &str,
    account: &str,
    zone: Option<&str>,
    spec: &TunnelSpec,
) -> Result<TunnelSpec, ApiError> {
    debug_assert_eq!(spec.kind, Kind::Managed);
    let zone_id = match zone {
        Some(id) => id.to_owned(),
        None => {
            let zones = client.zones(token, account)?;
            pick_zone(&spec.hostname, &zones)
                .ok_or_else(|| {
                    ApiError::Api(format!(
                        "no DNS zone of this account matches {}",
                        spec.hostname
                    ))
                })?
                .id
                .clone()
        }
    };
    let tunnel_id = client.create_tunnel(token, account, spec.name.trim())?;
    let mut access_app_id = String::new();
    // The Access application goes up before the DNS record, so the hostname never answers
    // for a moment with nothing in front of it.
    let rest = client
        .put_config(
            token,
            account,
            &tunnel_id,
            &spec.hostname,
            spec.target.trim(),
        )
        .and_then(|()| {
            if !spec.allowed_mail.is_empty() {
                access_app_id = client.create_access_app(
                    token,
                    account,
                    spec.name.trim(),
                    &spec.hostname,
                    &spec.allowed_mail,
                )?;
            }
            client.create_dns(token, &zone_id, &spec.hostname, &tunnel_id)
        });
    match rest {
        Ok(dns_record_id) => Ok(TunnelSpec {
            remote: Remote {
                account_id: account.to_owned(),
                tunnel_id,
                zone_id,
                dns_record_id,
                access_app_id,
            },
            ..spec.clone()
        }),
        Err(error) => {
            // Best effort: the original error is the one worth reporting.
            if !access_app_id.is_empty() {
                let _ = client.delete_access_app(token, account, &access_app_id);
            }
            let _ = client.delete_tunnel(token, account, &tunnel_id);
            Err(error)
        }
    }
}

/// Sets who may reach the hostname: creates the Access application, or updates its emails.
/// Returns the application id. Empty `mails` removes the protection (and returns an empty id):
/// the caller decides that is what the user chose.
pub fn protect(
    client: &Client,
    token: &str,
    spec: &TunnelSpec,
    mails: &[String],
) -> Result<String, ApiError> {
    let r = &spec.remote;
    let name = spec.name.trim();
    match (r.access_app_id.as_str(), mails.is_empty()) {
        ("", true) => Ok(String::new()),
        ("", false) => client.create_access_app(token, &r.account_id, name, &spec.hostname, mails),
        (app, true) => {
            client.delete_access_app(token, &r.account_id, app)?;
            Ok(String::new())
        }
        (app, false) => {
            client.update_access_app(token, &r.account_id, app, name, &spec.hostname, mails)?;
            Ok(app.to_owned())
        }
    }
}

/// Points the published hostname at another local service.
pub fn update_service(
    client: &Client,
    token: &str,
    spec: &TunnelSpec,
    service: &str,
) -> Result<(), ApiError> {
    let r = &spec.remote;
    client.put_config(
        token,
        &r.account_id,
        &r.tunnel_id,
        &spec.hostname,
        service.trim(),
    )
}

/// Deletes the DNS record, the Access application, then the Tunnel. The hostname goes first, so
/// nothing is reachable while the rest is torn down. Safe to call again after a partial failure.
pub fn delete(client: &Client, token: &str, spec: &TunnelSpec) -> Result<(), ApiError> {
    let r = &spec.remote;
    if !r.dns_record_id.is_empty() {
        client.delete_dns(token, &r.zone_id, &r.dns_record_id)?;
    }
    if !r.access_app_id.is_empty() {
        client.delete_access_app(token, &r.account_id, &r.access_app_id)?;
    }
    if !r.tunnel_id.is_empty() {
        client.clean_connections(token, &r.account_id, &r.tunnel_id)?;
        client.delete_tunnel(token, &r.account_id, &r.tunnel_id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    const ACCOUNT: &str = "abc123";
    const ZONE: &str = "beef01";
    const SECRET: &str = "super-secret-api-token";

    #[derive(Debug, Clone)]
    struct Seen {
        method: String,
        path: String,
        body: String,
        auth: String,
    }

    /// A one-request-per-connection fake Cloudflare API. `reply` maps (method, path) to (status, JSON).
    fn fake_api(
        reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
    ) -> (Client, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let (head, mut body) = loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&raw[..pos]).into_owned(),
                            raw[pos + 4..].to_vec(),
                        );
                    }
                    if n == 0 {
                        return;
                    }
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                while body.len() < length {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&buf[..n]);
                }
                let mut first = head.lines().next().unwrap().split(' ');
                let (method, path) = (
                    first.next().unwrap().to_owned(),
                    first.next().unwrap().to_owned(),
                );
                let auth = head
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("authorization: ")
                            .or_else(|| l.strip_prefix("Authorization: "))
                    })
                    .unwrap_or("")
                    .to_owned();
                let (status, json) = reply(&method, &path);
                log.lock().unwrap().push(Seen {
                    method,
                    path,
                    body: String::from_utf8_lossy(&body).into_owned(),
                    auth,
                });
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
            }
        });
        (Client::with_base(&base), seen)
    }

    fn ok(result: &str) -> (u16, String) {
        (
            200,
            format!(r#"{{"success":true,"errors":[],"result":{result}}}"#),
        )
    }

    fn failure(message: &str) -> (u16, String) {
        (
            400,
            format!(
                r#"{{"success":false,"errors":[{{"code":1,"message":"{message}"}}],"result":null}}"#
            ),
        )
    }

    fn spec() -> TunnelSpec {
        TunnelSpec {
            id: "1".into(),
            name: "multica".into(),
            kind: Kind::Managed,
            target: "http://localhost:13000".into(),
            hostname: "multica.example.com".into(),
            ..TunnelSpec::default()
        }
    }

    fn calls(seen: &Arc<Mutex<Vec<Seen>>>) -> Vec<String> {
        seen.lock()
            .unwrap()
            .iter()
            .map(|s| format!("{} {}", s.method, s.path))
            .collect()
    }

    #[test]
    fn create_runs_the_steps_in_order_and_never_leaks_the_token() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("GET", p) if p.starts_with("/zones") => ok(&format!(
                r#"[{{"id":"{ZONE}","name":"example.com"}},{{"id":"dead","name":"other.org"}}]"#
            )),
            ("POST", p) if p.ends_with("/cfd_tunnel") => {
                ok(r#"{"id":"1a2b-3c","token":"run-token"}"#)
            }
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.contains("/dns_records") => ok(r#"{"id":"fe01"}"#),
            other => panic!("unexpected {other:?}"),
        });
        let created = create(&client, SECRET, ACCOUNT, None, &spec()).unwrap();
        assert_eq!(
            created.remote,
            Remote {
                account_id: ACCOUNT.into(),
                tunnel_id: "1a2b-3c".into(),
                zone_id: ZONE.into(),
                dns_record_id: "fe01".into(),
                access_app_id: String::new()
            }
        );
        assert_eq!(
            calls(&seen),
            [
                format!("GET /zones?account.id={ACCOUNT}&per_page=50"),
                format!("POST /accounts/{ACCOUNT}/cfd_tunnel"),
                format!("PUT /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c/configurations"),
                format!("POST /zones/{ZONE}/dns_records"),
            ]
        );
        let log = seen.lock().unwrap();
        assert!(log.iter().all(|s| s.auth == format!("Bearer {SECRET}")));
        assert!(log.iter().all(|s| !s.body.contains(SECRET)));
        let dns: serde_json::Value = serde_json::from_str(&log[3].body).unwrap();
        assert_eq!(dns["type"], "CNAME");
        assert_eq!(dns["name"], "multica.example.com");
        assert_eq!(dns["content"], "1a2b-3c.cfargotunnel.com");
        assert_eq!(dns["proxied"], true);
        let config: serde_json::Value = serde_json::from_str(&log[2].body).unwrap();
        assert_eq!(
            config["config"]["ingress"][0]["hostname"],
            "multica.example.com"
        );
        assert_eq!(
            config["config"]["ingress"][0]["service"],
            "http://localhost:13000"
        );
        assert_eq!(config["config"]["ingress"][1]["service"], "http_status:404");
    }

    #[test]
    fn a_failed_dns_step_deletes_the_tunnel_it_just_created() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("GET", p) if p.starts_with("/zones") => {
                ok(&format!(r#"[{{"id":"{ZONE}","name":"example.com"}}]"#))
            }
            ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c"}"#),
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.contains("/dns_records") => failure("record already exists"),
            ("DELETE", _) => ok("{}"),
            other => panic!("unexpected {other:?}"),
        });
        let error = create(&client, SECRET, ACCOUNT, None, &spec()).unwrap_err();
        assert_eq!(
            error,
            ApiError::Api("record already exists (code 1)".into())
        );
        assert_eq!(
            calls(&seen).last().unwrap(),
            &format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c")
        );
    }

    fn protected_spec() -> TunnelSpec {
        TunnelSpec {
            allowed_mail: vec!["me@x.fr".into()],
            ..spec()
        }
    }

    #[test]
    fn the_access_app_goes_up_before_the_dns_record() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c"}"#),
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.ends_with("/access/apps") => ok(r#"{"id":"ac01"}"#),
            ("POST", p) if p.contains("/dns_records") => ok(r#"{"id":"fe01"}"#),
            other => panic!("unexpected {other:?}"),
        });
        let created = create(&client, SECRET, ACCOUNT, Some(ZONE), &protected_spec()).unwrap();
        assert_eq!(created.remote.access_app_id, "ac01");
        assert_eq!(
            calls(&seen),
            [
                format!("POST /accounts/{ACCOUNT}/cfd_tunnel"),
                format!("PUT /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c/configurations"),
                format!("POST /accounts/{ACCOUNT}/access/apps"),
                format!("POST /zones/{ZONE}/dns_records"),
            ]
        );
        let log = seen.lock().unwrap();
        let app: serde_json::Value = serde_json::from_str(&log[2].body).unwrap();
        assert_eq!(app["domain"], "multica.example.com");
        assert_eq!(
            app["policies"][0]["include"][0]["email"]["email"],
            "me@x.fr"
        );
        assert!(log.iter().all(|s| !s.body.contains(SECRET)));
    }

    #[test]
    fn a_refused_access_app_leaves_no_tunnel_and_no_dns_behind() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c"}"#),
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.ends_with("/access/apps") => {
                (403, r#"{"success":false,"errors":[]}"#.into())
            }
            ("DELETE", _) => ok("{}"),
            other => panic!("unexpected {other:?}"),
        });
        let error = create(&client, SECRET, ACCOUNT, Some(ZONE), &protected_spec()).unwrap_err();
        assert_eq!(
            error,
            ApiError::Unauthorized(403, "Account · Access · Edit", String::new())
        );
        let all = calls(&seen);
        assert!(all.iter().all(|c| !c.contains("dns_records")));
        assert_eq!(
            all.last().unwrap(),
            &format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c")
        );
    }

    #[test]
    fn a_failing_dns_step_also_removes_the_access_app() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c"}"#),
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.ends_with("/access/apps") => ok(r#"{"id":"ac01"}"#),
            ("POST", p) if p.contains("/dns_records") => failure("record exists"),
            ("DELETE", _) => ok("{}"),
            other => panic!("unexpected {other:?}"),
        });
        assert!(create(&client, SECRET, ACCOUNT, Some(ZONE), &protected_spec()).is_err());
        let all = calls(&seen);
        assert!(all.contains(&format!("DELETE /accounts/{ACCOUNT}/access/apps/ac01")));
        assert!(all.contains(&format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c")));
    }

    #[test]
    fn protect_creates_updates_or_removes_the_access_app() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("POST", p) if p.ends_with("/access/apps") => ok(r#"{"id":"ac01"}"#),
            _ => ok("{}"),
        });
        let mut managed = spec();
        managed.remote.account_id = ACCOUNT.into();
        let mails = vec!["me@x.fr".to_owned()];
        assert_eq!(protect(&client, SECRET, &managed, &mails).unwrap(), "ac01");
        managed.remote.access_app_id = "ac01".into();
        assert_eq!(protect(&client, SECRET, &managed, &mails).unwrap(), "ac01");
        assert_eq!(protect(&client, SECRET, &managed, &[]).unwrap(), "");
        assert_eq!(
            calls(&seen),
            [
                format!("POST /accounts/{ACCOUNT}/access/apps"),
                format!("PUT /accounts/{ACCOUNT}/access/apps/ac01"),
                format!("DELETE /accounts/{ACCOUNT}/access/apps/ac01"),
            ]
        );
    }

    #[test]
    fn delete_removes_the_access_app_between_dns_and_tunnel() {
        let (client, seen) = fake_api(|_, _| ok("{}"));
        let mut managed = spec();
        managed.remote = Remote {
            account_id: ACCOUNT.into(),
            tunnel_id: "1a2b-3c".into(),
            zone_id: ZONE.into(),
            dns_record_id: "fe01".into(),
            access_app_id: "ac01".into(),
        };
        delete(&client, SECRET, &managed).unwrap();
        assert_eq!(
            calls(&seen),
            [
                format!("DELETE /zones/{ZONE}/dns_records/fe01"),
                format!("DELETE /accounts/{ACCOUNT}/access/apps/ac01"),
                format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c/connections"),
                format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c"),
            ]
        );
    }

    #[test]
    fn a_known_zone_skips_the_zone_lookup() {
        let (client, seen) = fake_api(|method, path| match (method, path) {
            ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c"}"#),
            ("PUT", _) => ok("{}"),
            ("POST", p) if p.contains("/dns_records") => ok(r#"{"id":"fe01"}"#),
            other => panic!("unexpected {other:?}"),
        });
        let created = create(&client, SECRET, ACCOUNT, Some(ZONE), &spec()).unwrap();
        assert_eq!(created.remote.zone_id, ZONE);
        assert!(calls(&seen).iter().all(|c| !c.starts_with("GET /zones")));
    }

    #[test]
    fn a_hostname_outside_every_zone_creates_nothing() {
        let (client, seen) = fake_api(|_, _| ok(r#"[{"id":"dead","name":"other.org"}]"#));
        assert!(create(&client, SECRET, ACCOUNT, None, &spec()).is_err());
        assert_eq!(calls(&seen).len(), 1);
    }

    #[test]
    fn delete_removes_dns_then_connections_then_the_tunnel() {
        let (client, seen) = fake_api(|_, _| ok("{}"));
        let mut managed = spec();
        managed.remote = Remote {
            account_id: ACCOUNT.into(),
            tunnel_id: "1a2b-3c".into(),
            zone_id: ZONE.into(),
            dns_record_id: "fe01".into(),
            ..Remote::default()
        };
        delete(&client, SECRET, &managed).unwrap();
        assert_eq!(
            calls(&seen),
            [
                format!("DELETE /zones/{ZONE}/dns_records/fe01"),
                format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c/connections"),
                format!("DELETE /accounts/{ACCOUNT}/cfd_tunnel/1a2b-3c"),
            ]
        );
    }

    #[test]
    fn delete_can_be_repeated_when_things_are_already_gone() {
        let (client, _) = fake_api(|_, _| {
            (
                404,
                r#"{"success":false,"errors":[{"code":1003,"message":"not found"}],"result":null}"#
                    .into(),
            )
        });
        let mut managed = spec();
        managed.remote = Remote {
            account_id: ACCOUNT.into(),
            tunnel_id: "1a2b-3c".into(),
            zone_id: ZONE.into(),
            dns_record_id: "fe01".into(),
            ..Remote::default()
        };
        assert_eq!(delete(&client, SECRET, &managed), Ok(()));
    }

    #[test]
    fn a_refused_token_is_reported_as_such() {
        let (client, _) = fake_api(|_, _| (403, r#"{"success":false,"errors":[]}"#.into()));
        assert_eq!(
            client.create_tunnel(SECRET, ACCOUNT, "x"),
            Err(ApiError::Unauthorized(
                403,
                "Account · Cloudflare One Connector: cloudflared · Edit",
                String::new()
            ))
        );
    }

    #[test]
    fn the_run_token_is_read_from_the_result_string() {
        let (client, _) = fake_api(|_, _| ok(r#""eyJhIjoiNGE2Mi""#));
        assert_eq!(
            client.run_token(SECRET, ACCOUNT, "1a2b-3c").unwrap(),
            "eyJhIjoiNGE2Mi"
        );
    }

    #[test]
    fn zone_choice_prefers_the_most_specific_parent() {
        let zones = [
            Zone {
                id: "1".into(),
                name: "example.com".into(),
            },
            Zone {
                id: "2".into(),
                name: "lab.example.com".into(),
            },
            Zone {
                id: "3".into(),
                name: "ample.com".into(),
            },
        ];
        assert_eq!(pick_zone("a.lab.example.com", &zones).unwrap().id, "2");
        assert_eq!(pick_zone("multica.example.com", &zones).unwrap().id, "1");
        assert_eq!(pick_zone("example.com", &zones).unwrap().id, "1");
        assert!(pick_zone("notexample.com", &zones[..1]).is_none());
    }

    use crate::api::Zone;
}
