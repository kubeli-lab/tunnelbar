//! The first launch through the bridge object the app uses, on a temporary home and a temporary
//! configuration folder: the Kubeport file is placed where Kubeport keeps it and found there.
//! One test in this file, so it can set `HOME` before anything else reads it.

use std::sync::Arc;

use tunnelbar_ffi::{KindView, TunnelListener, Tunnelbar};

struct Silent;
impl TunnelListener for Silent {
    fn changed(&self) {}
}

const KUBEPORT: &str = r#"
[[forward]]
name = "pg-staging"
context = "staging"
namespace = "db"
service = "postgres"
remote_port = 5432

[[forward]]
name = "redis-0"
context = "prod"
namespace = "cache"
pod = "redis-0"
remote_port = 6379
local_port = 16379
idle_timeout = 90
"#;

fn open(config: &std::path::Path) -> Arc<Tunnelbar> {
    Tunnelbar::new(Some(config.display().to_string()), Box::new(Silent)).unwrap()
}

#[test]
fn the_first_launch_imports_once_from_the_default_place_and_never_touches_the_file() {
    let root = std::env::temp_dir().join(format!("tunnelbar-first-launch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    let kubeport = home.join("Library/Application Support/Kubeport/config.toml");
    std::fs::create_dir_all(kubeport.parent().unwrap()).unwrap();
    std::fs::write(&kubeport, KUBEPORT).unwrap();
    // SAFETY: the only test of this binary, and nothing else has started a thread that reads it.
    unsafe { std::env::set_var("HOME", &home) };
    let config = root.join("tunnelbar/config.toml");

    let core = open(&config);
    let report = core.import_kubeport_on_first_launch().unwrap().unwrap();
    assert!(report.found);
    assert_eq!(report.path, kubeport.display().to_string());
    assert_eq!(report.added, ["pg-staging", "redis-0"]);

    let tunnels = core.snapshot().tunnels;
    assert_eq!(tunnels.len(), 2);
    assert!(tunnels.iter().all(|t| t.spec.kind == KindView::Forward));
    assert_eq!(tunnels[1].spec.idle_minutes, Some(90));
    assert_eq!(tunnels[1].spec.forward_local_port, 16379);

    // The next launch, on the same files: nothing happens, whatever the user did in between.
    core.forget(tunnels[0].spec.id.clone()).unwrap();
    drop(core);
    let core = open(&config);
    assert!(core.import_kubeport_on_first_launch().unwrap().is_none());
    assert_eq!(core.snapshot().tunnels.len(), 1);

    // On demand the same function runs again and brings back what is missing.
    let again = core.import_kubeport(None).unwrap();
    assert_eq!(again.added, ["pg-staging"]);
    assert_eq!(again.already_present, ["redis-0"]);

    assert_eq!(std::fs::read_to_string(&kubeport).unwrap(), KUBEPORT);
    let _ = std::fs::remove_dir_all(root);
}
