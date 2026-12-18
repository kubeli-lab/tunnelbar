use super::*;
use crate::spec::{ClusterOrigin, Remote, Resource};
use crate::testkit::{Seen, failure, fake_api, fake_bin, ok};
use std::path::PathBuf;
use std::sync::Arc;

const ZONE: &str = "beef01";
const TUNNEL: &str = "1a2b3c4d-0000-0000-0000-000000000000";

/// One directory per test: they run in parallel and each removes its own.
fn scratch() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tunnelbar-ws-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Fixture {
    dir: PathBuf,
    ws: Workspace,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    fn calls(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .map(|s| format!("{} {}", s.method, s.path))
            .collect()
    }

    fn saved(&self, id: &str) -> TunnelSpec {
        self.ws.find(id).unwrap()
    }

    fn config_path(&self) -> PathBuf {
        self.dir.join("app/config.toml")
    }
}

fn open(
    config: &str,
    kubectl: Option<PathBuf>,
    reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
) -> Fixture {
    let dir = scratch();
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::write(dir.join("app/config.toml"), config).unwrap();
    let (client, seen) = fake_api(reply);
    let env = Env {
        config_path: dir.join("app/config.toml"),
        home: dir.join("home"),
        client,
        kubectl_override: kubectl,
    };
    let ws = Workspace::open(env, Arc::new(|| {})).unwrap();
    Fixture { dir, ws, seen }
}

const MANAGED: &str = r#"
account_id = "abc123"

[[tunnel]]
id = "m1"
name = "multica"
kind = "managed"
target = "http://localhost:13000"
hostname = "multica.example.com"
allowed_mail = ["me@x.fr"]
[tunnel.remote]
account_id = "abc123"
tunnel_id = "1a2b3c4d-0000-0000-0000-000000000000"
zone_id = "beef01"
dns_record_id = "fe01"
access_app_id = "ac01"
"#;

fn draft(kind: Kind) -> TunnelSpec {
    TunnelSpec {
        id: "new".into(),
        name: "  web ".into(),
        kind,
        target: " http://localhost:3000 ".into(),
        hostname: " Web.Example.com ".into(),
        allowed_mail: vec!["me@x.fr".into(), " ".into()],
        ..TunnelSpec::default()
    }
}

fn managed_api(method: &str, path: &str) -> (u16, String) {
    match (method, path) {
        ("GET", p) if p.starts_with("/zones") => {
            ok(&format!(r#"[{{"id":"{ZONE}","name":"example.com"}}]"#))
        }
        ("POST", p) if p.ends_with("/cfd_tunnel") => ok(r#"{"id":"1a2b-3c","token":"t"}"#),
        ("POST", p) if p.ends_with("/access/apps") => ok(r#"{"id":"ac01"}"#),
        ("POST", p) if p.contains("/dns_records") => ok(r#"{"id":"fe01"}"#),
        _ => ok("{}"),
    }
}

#[test]
fn a_new_managed_tunnel_is_created_in_cloudflare_then_recorded_normalized() {
    let f = open("account_id = \"abc123\"\n", None, managed_api);
    let saved = f.ws.save(Some("tok"), draft(Kind::Managed)).unwrap().spec;
    assert_eq!(saved.name, "web");
    assert_eq!(saved.hostname, "web.example.com");
    assert_eq!(saved.allowed_mail, ["me@x.fr"]);
    assert_eq!(saved.remote.tunnel_id, "1a2b-3c");
    assert_eq!(f.saved("new"), saved);
    // On disk too: a new workspace reading the file sees it.
    assert_eq!(Config::load(&f.config_path()).unwrap().tunnels, [saved]);
}

#[test]
fn a_managed_tunnel_that_cannot_be_recorded_is_deleted_from_cloudflare_again() {
    let f = open("account_id = \"abc123\"\n", None, managed_api);
    // The directory of the configuration turns into a file: writing it now fails.
    std::fs::remove_dir_all(f.dir.join("app")).unwrap();
    std::fs::write(f.dir.join("app"), "in the way").unwrap();
    let result = f.ws.save(Some("tok"), draft(Kind::Managed));
    assert!(matches!(result, Err(Error::Config(_))), "{result:?}");
    let calls = f.calls();
    assert!(
        calls.contains(&"DELETE /zones/beef01/dns_records/fe01".to_owned()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"DELETE /accounts/abc123/cfd_tunnel/1a2b-3c".to_owned()),
        "{calls:?}"
    );
    assert!(
        f.ws.tunnels().is_empty(),
        "nothing is kept in memory either"
    );
}

#[test]
fn an_edit_records_each_remote_step_even_when_a_later_one_fails() {
    let f = open(MANAGED, None, |method, path| match (method, path) {
        ("PUT", p) if p.contains("/access/apps") => failure("access is down"),
        _ => ok("{}"),
    });
    let mut edit = f.saved("m1");
    edit.target = "http://localhost:9999".into();
    edit.allowed_mail = vec!["you@x.fr".into()];
    let result = f.ws.save(Some("tok"), edit);
    assert!(matches!(result, Err(Error::Api(_))), "{result:?}");
    let now = f.saved("m1");
    assert_eq!(
        now.target, "http://localhost:9999",
        "the first step is applied and saved"
    );
    assert_eq!(now.allowed_mail, ["me@x.fr"], "the second is not");
}

#[test]
fn an_edit_that_changes_nothing_remote_makes_no_api_call() {
    let f = open(MANAGED, None, |_, _| panic!("no call expected"));
    let mut edit = f.saved("m1");
    edit.idle_minutes = Some(5);
    let saved = f.ws.save(None, edit).unwrap().spec;
    assert_eq!(saved.idle_minutes, Some(5));
    assert!(f.calls().is_empty());
}

#[test]
fn a_saved_tunnel_keeps_what_cloudflare_gave_it_whatever_the_form_sends() {
    let f = open(MANAGED, None, |_, _| panic!("no call expected"));
    let mut edit = f.saved("m1");
    edit.name = "renamed".into();
    edit.hostname = "other.example.com".into();
    edit.remote = Remote::default();
    let saved = f.ws.save(None, edit).unwrap().spec;
    assert_eq!(
        (saved.name.as_str(), saved.hostname.as_str()),
        ("multica", "multica.example.com")
    );
    assert_eq!(saved.remote.tunnel_id, TUNNEL);
}

#[test]
fn a_tunnel_cannot_become_a_managed_one_by_editing() {
    let f = open("", None, |_, _| panic!("no call expected"));
    f.ws.save(None, draft(Kind::Quick)).unwrap();
    let mut edit = f.saved("new");
    edit.kind = Kind::Managed;
    assert!(matches!(f.ws.save(None, edit), Err(Error::Invalid(_))));
}

#[test]
fn a_quick_tunnel_saves_without_any_network() {
    let f = open("", None, |_, _| panic!("no call expected"));
    let saved = f.ws.save(None, draft(Kind::Quick)).unwrap().spec;
    assert_eq!(saved.target, "http://localhost:3000");
    assert_eq!(saved.allowed_mail, ["me@x.fr"]);
    assert!(!saved.public && saved.k8s.namespace.is_empty());
}

#[test]
fn an_unprotected_managed_tunnel_never_starts() {
    let f = open(
        &MANAGED.replace("access_app_id = \"ac01\"\n", ""),
        None,
        |_, _| panic!("no call expected"),
    );
    let result = f.ws.start("m1", Some("any-token"));
    assert!(matches!(result, Err(Error::NotProtected)), "{result:?}");
}

#[test]
fn protection_needs_emails_or_an_explicit_public_choice() {
    let f = open(MANAGED, None, |_, _| panic!("no call expected"));
    let mut edit = f.saved("m1");
    edit.allowed_mail = vec!["  ".into()];
    let result = f.ws.save(Some("tok"), edit);
    assert!(
        matches!(result, Err(Error::Spec(SpecError::NeedsAccess))),
        "{result:?}"
    );
}

#[test]
fn a_tunnel_has_its_own_idle_timeout_and_gives_it_back() {
    let f = open(MANAGED, None, |_, _| panic!("no call expected"));
    let status = |f: &Fixture| f.ws.tunnels().remove(0);
    assert_eq!(
        (f.ws.idle_timeout_minutes(), status(&f).idle_minutes),
        (30, 30)
    );
    let mut edit = f.saved("m1");
    edit.idle_minutes = Some(0);
    f.ws.save(None, edit).unwrap();
    assert_eq!(status(&f).idle_minutes, 0);
    // The app-wide setting is separate and left alone.
    f.ws.set_idle_timeout_minutes(10).unwrap();
    assert_eq!(status(&f).idle_minutes, 0);
    let mut edit = f.saved("m1");
    edit.idle_minutes = None;
    f.ws.save(None, edit).unwrap();
    assert_eq!(status(&f).idle_minutes, 10);
    assert!(
        matches!(f.ws.stop("nope"), Ok(())),
        "stopping nothing is fine"
    );
}

#[test]
fn the_account_list_says_what_is_missing() {
    let f = open("", None, |_, _| {
        ok(r#"[{"id":"a1","name":"A"},{"id":"a2","name":"B"}]"#)
    });
    assert_eq!(f.ws.list_remote(None).unwrap(), Listing::NotConfigured);
    assert!(!f.ws.credentials_ready(None));
    // A token that sees two accounts cannot pick one by itself.
    assert!(!f.ws.credentials_ready(Some("tok")));
    match f.ws.list_remote(Some("tok")).unwrap() {
        Listing::NeedsAccount(accounts) => assert_eq!(accounts.len(), 2),
        other => panic!("{other:?}"),
    }
    f.ws.set_account("a1").unwrap();
    assert!(f.ws.credentials_ready(Some("tok")));
}

/// In-cluster tunnel with a `kubectl` that serves one pod's metrics and refuses to scale
/// until `<dir>/scale-ok` exists.
fn clustered() -> Fixture {
    let config = MANAGED.replace(
        "kind = \"managed\"\n",
        "kind = \"managed\"\nidle_minutes = 1\n",
    ) + "[tunnel.k8s]\ncontext = \"\"\nnamespace = \"web\"\n";
    let mut f = open(&config, None, |_, _| panic!("no call expected"));
    let script = format!(
        "case \"$*\" in\n *\"get pods\"*) echo pod-1;;\n *--raw*) echo 'cloudflared_tunnel_total_requests 5';;\n *scale*) [ -f '{0}/scale-ok' ] || {{ echo boom >&2; exit 1; }};;\nesac",
        f.dir.display()
    );
    f.ws.env.kubectl_override = Some(fake_bin(&f.dir, "kubectl", &script));
    f
}

#[test]
fn a_tunnel_without_traffic_is_stopped_and_a_failed_stop_is_retried() {
    let f = clustered();
    f.ws.set_cluster("m1", ClusterState::Running);
    let t0 = Instant::now();
    assert!(
        f.ws.enforce_idle_timeout_at(t0).is_empty(),
        "the clock starts at the first look"
    );
    let later = t0 + Duration::from_secs(120);
    assert!(
        f.ws.enforce_idle_timeout_at(later).is_empty(),
        "scale fails: not stopped"
    );
    std::fs::write(f.dir.join("scale-ok"), "").unwrap();
    assert_eq!(
        f.ws.enforce_idle_timeout_at(later),
        ["multica"],
        "tried again at once"
    );
    assert_eq!(f.ws.tunnels()[0].state, RunState::Idle);
}

/// A Managed Tunnel that serves a Service of a cluster, its local port not chosen yet.
fn origin_draft() -> TunnelSpec {
    TunnelSpec {
        id: "new".into(),
        name: "site".into(),
        kind: Kind::Managed,
        hostname: "site.example.com".into(),
        allowed_mail: vec!["me@x.fr".into()],
        origin: Some(ClusterOrigin {
            context: "c".into(),
            namespace: "web".into(),
            resource: Resource::Service("site".into()),
            port: 80,
            local_port: 0,
        }),
        ..TunnelSpec::default()
    }
}

/// The ingress service URLs the fake Cloudflare was sent, in order.
fn ingress_urls(f: &Fixture) -> Vec<String> {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == "PUT" && s.path.ends_with("/configurations"))
        .map(|s| {
            let body: serde_json::Value = serde_json::from_str(&s.body).unwrap();
            body["config"]["ingress"][0]["service"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn local_port(spec: &TunnelSpec) -> u16 {
    spec.origin.as_ref().unwrap().local_port
}

#[test]
fn a_managed_tunnel_serving_a_service_gets_its_local_port_at_save_and_cloudflare_the_local_url() {
    let f = open("account_id = \"abc123\"\n", None, managed_api);
    let saved = f.ws.save(Some("tok"), origin_draft()).unwrap().spec;
    let port = local_port(&saved);
    assert_ne!(port, 0, "chosen once, at save");
    assert_eq!(saved.target, "");
    assert_eq!(
        ingress_urls(&f),
        [format!("http://127.0.0.1:{port}")],
        "Cloudflare is sent the local URL, not a Service address"
    );
    assert_eq!(f.saved("new"), saved);
    assert_eq!(Config::load(&f.config_path()).unwrap().tunnels, [saved]);
}

#[test]
fn an_edit_keeps_the_local_port_of_a_managed_tunnel_and_only_a_new_port_reaches_cloudflare() {
    let f = open("account_id = \"abc123\"\n", None, managed_api);
    let saved = f.ws.save(Some("tok"), origin_draft()).unwrap().spec;
    let port = local_port(&saved);

    // The form names no port: the Tunnel's own stays. Another Service behind it is not news to
    // Cloudflare, which only keeps the URL.
    let mut edit = origin_draft();
    edit.origin.as_mut().unwrap().resource = Resource::Service("other".into());
    edit.origin.as_mut().unwrap().port = 8080;
    let edited = f.ws.save(Some("tok"), edit).unwrap().spec;
    assert_eq!(local_port(&edited), port);
    assert_eq!(
        edited.origin.as_ref().unwrap().resource,
        Resource::Service("other".into())
    );
    assert_eq!(
        f.saved("new"),
        edited,
        "recorded though Cloudflare was not told"
    );
    assert_eq!(ingress_urls(&f).len(), 1);

    // A port the user chose is a new URL.
    let mut edit = edited.clone();
    edit.origin.as_mut().unwrap().local_port = port.wrapping_add(1).max(1025);
    let moved = f.ws.save(Some("tok"), edit.clone()).unwrap().spec;
    assert_eq!(local_port(&moved), local_port(&edit));
    assert_eq!(
        ingress_urls(&f).last().unwrap(),
        &format!("http://127.0.0.1:{}", local_port(&edit))
    );
}

#[test]
fn a_managed_tunnel_can_switch_from_a_url_to_a_service_and_back() {
    let f = open(MANAGED, None, |_, _| ok("{}"));
    let mut edit = f.saved("m1");
    edit.target.clear();
    edit.origin = origin_draft().origin;
    let saved = f.ws.save(Some("tok"), edit).unwrap().spec;
    let port = local_port(&saved);
    assert_eq!(ingress_urls(&f), [format!("http://127.0.0.1:{port}")]);

    let mut back = saved;
    back.origin = None;
    back.target = "http://localhost:9999".into();
    f.ws.save(Some("tok"), back).unwrap();
    assert_eq!(ingress_urls(&f).last().unwrap(), "http://localhost:9999");
    assert_eq!(f.saved("m1").origin, None);
}

#[test]
fn a_quick_tunnel_serving_a_service_saves_without_a_port_or_any_network() {
    let f = open("", None, |_, _| panic!("no call expected"));
    let mut draft = origin_draft();
    draft.kind = Kind::Quick;
    draft.hostname.clear();
    draft.origin.as_mut().unwrap().local_port = 4242;
    let saved = f.ws.save(None, draft).unwrap().spec;
    assert_eq!(local_port(&saved), 0, "picked at each start");
    assert!(f.calls().is_empty());
}

#[test]
fn a_tunnel_with_a_url_and_a_service_is_refused_and_nothing_is_created() {
    let f = open("account_id = \"abc123\"\n", None, |_, _| {
        panic!("no call expected")
    });
    let mut both = origin_draft();
    both.target = "http://localhost:3000".into();
    assert!(matches!(
        f.ws.save(Some("tok"), both),
        Err(Error::Spec(SpecError::TargetAndOrigin))
    ));
    let mut in_cluster = origin_draft();
    in_cluster.k8s = crate::spec::K8s {
        context: "c".into(),
        namespace: "web".into(),
    };
    assert!(matches!(
        f.ws.save(Some("tok"), in_cluster),
        Err(Error::Spec(SpecError::OriginInCluster))
    ));
    assert!(f.ws.tunnels().is_empty());
}

fn status_of(state: RunState, forward: Option<ForwardStatus>) -> TunnelStatus {
    TunnelStatus {
        spec: TunnelSpec::default(),
        state,
        url: None,
        logs: Vec::new(),
        forward,
        origin_forward: None,
        idle_minutes: 0,
    }
}

#[test]
fn a_tunnel_is_switched_on_while_it_starts_or_runs() {
    assert!(status_of(RunState::Starting, None).switched_on());
    assert!(status_of(RunState::Running, None).switched_on());
    assert!(!status_of(RunState::Idle, None).switched_on());
    assert!(!status_of(RunState::Failed("exit 1".into()), None).switched_on());
}

#[test]
fn a_forward_in_error_is_switched_on_but_not_running() {
    use crate::forward::{RealState, Reason};
    let on = |real| ForwardStatus {
        active: true,
        real,
        idle_deadline: None,
    };
    let failed = RunState::Failed("denied".into());
    // The engine stops retrying; only switching it off and on again starts it over.
    let error = status_of(
        failed.clone(),
        Some(on(Some(RealState::Error(Reason::NoReadyPod)))),
    );
    assert!(error.switched_on());
    assert!(!error.state.is_active());
    // Off, whatever the engine remembers.
    let off = ForwardStatus {
        active: false,
        real: Some(RealState::Error(Reason::NoReadyPod)),
        idle_deadline: None,
    };
    assert!(!status_of(RunState::Idle, Some(off)).switched_on());
    assert!(status_of(RunState::Starting, Some(on(None))).switched_on());
}
