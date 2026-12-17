//! Running the Forwards: one thread with its own async runtime, started when the first Forward
//! starts and not before, so an app with no Forward pays nothing for it.
//!
//! The rest of the core is synchronous, so the engine's `Manager` lives on that thread and is
//! driven by a command channel. Its statuses come back through the `Manager`'s own watch channel;
//! a task on the same thread copies them into `Shared`, which `Workspace` reads, and calls the
//! `Notify` callback when what a Forward shows (active, Connected, Reconnecting, Error) changed.
//! The engine's `Config` is built here from the saved specs and never written to a file. It holds
//! one Forward for each saved Forward, and one hidden one, named after the tunnel, for each
//! Quick or Managed tunnel that serves a cluster Service: the user never sees those as entries.
//!
//! The creation form's lists (contexts, namespaces, Services and Pods) come from the same thread:
//! `Workspace` sends a request with a reply channel and blocks on the answer. The cluster call
//! itself runs as a task beside the command loop, so a slow cluster never holds up a start or a
//! stop. Asking starts the thread like a first start does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::forward::catalog::TargetChoice;
use crate::forward::cluster::kube::KubeConnector;
use crate::forward::cluster::{Cluster, Connector};
use crate::forward::{
    self, Config, ForwardStatus, HeldPort, IdleTimeout, Manager, Reason, Statuses, Target,
};
use crate::process::Notify;
use crate::spec::{Kind, Resource, TunnelSpec};

use super::lock;

/// A Forward the engine deactivated because another one took its local port. Saved ids on the
/// engine thread; `Workspace::take_displaced` turns them into names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Displaced {
    /// The Forward that was deactivated.
    pub id: String,
    /// The Forward that took its local port.
    pub by: String,
}

/// What the engine thread publishes and `Workspace` reads. Keys are saved ids: the engine's name
/// for a Forward is the id of its spec.
#[derive(Default)]
struct Shared {
    statuses: Statuses,
    /// Forwards whose idle timeout ran out and that the engine thread deactivated.
    expired: Vec<String>,
    displaced: Vec<Displaced>,
}

/// Why a list for the creation form could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiscoveryError {
    /// The cluster could not be reached: no such context, a broken kubeconfig. The reason is
    /// typed, like a Forward's, so the UI can translate it.
    #[error("{0}")]
    Cluster(Reason),
    /// The cluster answered with an error (access denied, unreachable API): its own words.
    #[error("{0}")]
    Api(String),
}

type Reply<T> = oneshot::Sender<Result<T, DiscoveryError>>;

/// A question of the creation form, with where to send the answer.
enum Discover {
    Contexts(Reply<Vec<String>>),
    Namespaces {
        context: String,
        reply: Reply<Vec<String>>,
    },
    Targets {
        context: String,
        namespace: String,
        reply: Reply<Vec<TargetChoice>>,
    },
}

enum Command {
    Replace(Config),
    /// With the local port it will listen on, if the caller picked and holds it.
    Activate(String, Option<HeldPort>),
    Deactivate(String),
    DeactivateAll,
    Discover(Discover),
    Shutdown,
}

/// Starts the engine thread: given the `Config` it begins with, the shared state to publish to
/// and the callback to call. Generic over the connector inside, so `Workspace` is not.
type Launch =
    Box<dyn Fn(Config, Arc<Mutex<Shared>>, Notify) -> UnboundedSender<Command> + Send + Sync>;

pub(super) struct Forwards {
    launch: Launch,
    notify: Notify,
    shared: Arc<Mutex<Shared>>,
    /// `None` until the first Forward starts.
    commands: Mutex<Option<UnboundedSender<Command>>>,
    /// The local port a Quick tunnel's hidden Forward listens on for its current run, by tunnel
    /// id. It is picked at each start and saved nowhere, so every `Config` built while the tunnel
    /// runs, whatever the reason, has to be given it again.
    run_ports: Mutex<HashMap<String, u16>>,
    /// Tests give an idle timeout of one minute this much time, so they need not wait for it.
    #[cfg(test)]
    minute: std::time::Duration,
}

impl Forwards {
    /// The real clusters, reached through the user's kubeconfig and login shell.
    pub fn kube(notify: Notify) -> Self {
        Self::with_connector(notify, || {
            KubeConnector::new(forward::login_shell_env().into())
        })
    }

    /// `connector` is called on the engine thread, when it starts.
    pub fn with_connector<C: Connector>(
        notify: Notify,
        connector: impl Fn() -> C + Send + Sync + 'static,
    ) -> Self {
        let connector = Arc::new(connector);
        Self {
            launch: Box::new(move |config, shared, notify| {
                let (commands, inbox) = unbounded_channel();
                let connector = Arc::clone(&connector);
                std::thread::Builder::new()
                    .name("tunnelbar-forwards".into())
                    .spawn(move || run(connector(), config, inbox, shared, notify))
                    .expect("the OS gave a thread");
                commands
            }),
            notify,
            shared: Arc::default(),
            commands: Mutex::new(None),
            run_ports: Mutex::default(),
            #[cfg(test)]
            minute: std::time::Duration::from_secs(60),
        }
    }

    #[cfg(test)]
    pub fn with_minute(mut self, minute: std::time::Duration) -> Self {
        self.minute = minute;
        self
    }

    /// Whether the engine thread exists.
    #[cfg(test)]
    pub fn running(&self) -> bool {
        lock(&self.commands).is_some()
    }

    pub fn status(&self, id: &str) -> ForwardStatus {
        lock(&self.shared)
            .statuses
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    /// The engine thread's mailbox, starting the thread if it is not running. `specs` are the saved
    /// Tunnels and `default_idle_minutes` the app-wide idle timeout: the thread begins with them.
    fn sender(&self, specs: &[TunnelSpec], default_idle_minutes: u32) -> UnboundedSender<Command> {
        lock(&self.commands)
            .get_or_insert_with(|| {
                let config = self.config(specs, default_idle_minutes);
                (self.launch)(config, Arc::clone(&self.shared), Arc::clone(&self.notify))
            })
            .clone()
    }

    /// Makes a Forward Active, starting the engine thread if it is not running. Returns at once:
    /// the state follows through `status` and the `Notify` callback.
    /// `held` is the local port the Forward listens on, when the caller picked it and holds it
    /// until the engine thread takes it over: a Quick tunnel's, which no `Config` names.
    pub fn activate(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
        id: &str,
        held: Option<HeldPort>,
    ) {
        let _ = self
            .sender(specs, default_idle_minutes)
            .send(Command::Activate(id.to_owned(), held));
    }

    /// Asks the engine thread and waits for its answer: blocks for as long as the cluster takes.
    fn ask<T>(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
        request: impl FnOnce(Reply<T>) -> Discover,
    ) -> Result<T, DiscoveryError> {
        let stopped = || DiscoveryError::Api("the Forward engine stopped".into());
        let (reply, answer) = oneshot::channel();
        self.sender(specs, default_idle_minutes)
            .send(Command::Discover(request(reply)))
            .map_err(|_| stopped())?;
        answer.blocking_recv().unwrap_or_else(|_| Err(stopped()))
    }

    /// The kubeconfig's contexts, sorted.
    pub fn contexts(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
    ) -> Result<Vec<String>, DiscoveryError> {
        self.ask(specs, default_idle_minutes, Discover::Contexts)
    }

    pub fn namespaces(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
        context: &str,
    ) -> Result<Vec<String>, DiscoveryError> {
        self.ask(specs, default_idle_minutes, |reply| Discover::Namespaces {
            context: context.to_owned(),
            reply,
        })
    }

    pub fn targets(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
        context: &str,
        namespace: &str,
    ) -> Result<Vec<TargetChoice>, DiscoveryError> {
        self.ask(specs, default_idle_minutes, |reply| Discover::Targets {
            context: context.to_owned(),
            namespace: namespace.to_owned(),
            reply,
        })
    }

    /// The saved Forwards changed. Forwards the change touches become Inactive. With no engine
    /// thread there is nothing to tell: the next start begins with the current config.
    pub fn replace(&self, specs: &[TunnelSpec], default_idle_minutes: u32) {
        if lock(&self.commands).is_some() {
            self.send(Command::Replace(self.config(specs, default_idle_minutes)));
        }
    }

    /// A Quick tunnel's hidden Forward listens here until the next start sets another port.
    pub fn set_run_port(&self, id: &str, port: u16) {
        lock(&self.run_ports).insert(id.to_owned(), port);
    }

    /// Whether another Forward that shares `id`'s local port is switched on: switching `id` on
    /// would turn it off, and a tunnel's hidden Forward does not take a port from anyone.
    pub fn port_held_by_another(
        &self,
        specs: &[TunnelSpec],
        default_idle_minutes: u32,
        id: &str,
    ) -> bool {
        let config = self.config(specs, default_idle_minutes);
        config
            .rivals(id)
            .iter()
            .any(|rival| self.status(&rival.name).active)
    }

    fn config(&self, specs: &[TunnelSpec], default_idle_minutes: u32) -> Config {
        let ports = lock(&self.run_ports).clone();
        let specs: Vec<TunnelSpec> = specs
            .iter()
            .cloned()
            .map(|mut spec| {
                if let (Some(origin), Some(port)) = (spec.origin.as_mut(), ports.get(&spec.id))
                    && origin.local_port == 0
                {
                    origin.local_port = *port;
                }
                spec
            })
            .collect();
        #[allow(unused_mut)]
        let mut config = engine_config(&specs, default_idle_minutes);
        #[cfg(test)]
        for forward in &mut config.forwards {
            if let IdleTimeout::After(d) = forward.idle_timeout {
                forward.idle_timeout =
                    IdleTimeout::After(d.mul_f64(self.minute.as_secs_f64() / 60.0));
            }
        }
        config
    }

    pub fn deactivate(&self, id: &str) {
        self.send(Command::Deactivate(id.to_owned()));
    }

    pub fn deactivate_all(&self) {
        self.send(Command::DeactivateAll);
    }

    fn send(&self, command: Command) {
        if let Some(commands) = lock(&self.commands).as_ref() {
            let _ = commands.send(command);
        }
    }

    /// Forwards deactivated by their idle timeout since the last call.
    pub fn take_expired(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.shared).expired)
    }

    /// Forwards deactivated because another one took their local port, since the last call.
    pub fn take_displaced(&self) -> Vec<Displaced> {
        std::mem::take(&mut lock(&self.shared).displaced)
    }
}

impl Drop for Forwards {
    /// The thread ends on its own: a slow cluster call must not hold up quitting.
    fn drop(&mut self) {
        self.send(Command::Shutdown);
    }
}

/// The engine's `Config`: the saved Forwards, and the hidden Forward of each tunnel that serves
/// a cluster Service. `default_idle_minutes` is the app-wide idle timeout. A spec that would not
/// validate (a hand-edited file) is left out: it cannot start.
pub(super) fn engine_config(specs: &[TunnelSpec], default_idle_minutes: u32) -> Config {
    Config {
        kubeconfig: None,
        idle_timeout_minutes: Some(default_idle_minutes),
        forwards: specs.iter().filter_map(engine_forward).collect(),
    }
}

fn engine_forward(spec: &TunnelSpec) -> Option<forward::Forward> {
    if spec.validate().is_err() {
        return None;
    }
    let target = |resource: &Resource| match resource {
        Resource::Service(name) => Target::Service(name.clone()),
        Resource::Pod(name) => Target::Pod(name.clone()),
    };
    match (spec.kind, &spec.origin) {
        (Kind::Forward, _) => Some(forward::Forward {
            name: spec.id.clone(),
            context: spec.k8s.context.clone(),
            namespace: spec.k8s.namespace.clone(),
            target: target(&spec.forward.resource),
            remote_port: spec.forward.remote_port,
            local_port: spec.forward.local_port,
            idle_timeout: spec
                .idle_minutes
                .map_or(IdleTimeout::Inherit, IdleTimeout::from_minutes),
        }),
        // A Quick tunnel that has not picked its port yet has nothing to listen on.
        (_, Some(origin)) if origin.local_port != 0 => Some(forward::Forward {
            name: spec.id.clone(),
            context: origin.context.clone(),
            namespace: origin.namespace.clone(),
            target: target(&origin.resource),
            remote_port: origin.port,
            local_port: origin.local_port,
            // The tunnel's own idle timeout (cloudflared's traffic) stops the pair together.
            idle_timeout: IdleTimeout::Never,
        }),
        _ => None,
    }
}

/// What a Forward shows: the part of a status the user can see.
fn shown(status: &ForwardStatus) -> (bool, &Option<forward::RealState>) {
    (status.active, &status.real)
}

/// Makes a Forward Active, and records the Forwards it displaced.
async fn activate<C: Connector>(
    manager: &mut Manager<C>,
    shared: &Mutex<Shared>,
    id: String,
    held: Option<HeldPort>,
) {
    if let Some(held) = held
        && let Err(e) = manager.adopt_port(&id, held)
    {
        tracing::warn!("cannot take over a Forward's local port: {e}");
    }
    match manager.activate(&id).await {
        Ok(rivals) => {
            lock(shared)
                .displaced
                .extend(rivals.into_iter().map(|rival| Displaced {
                    id: rival,
                    by: id.clone(),
                }));
        }
        Err(e) => tracing::warn!("cannot activate a Forward: {e}"),
    }
}

/// Answers a question of the form. The contexts are read from the kubeconfig at once; a listing
/// is a task of its own, so the command loop goes on while the cluster thinks.
async fn discover<C: Connector>(manager: &mut Manager<C>, question: Discover) {
    match question {
        Discover::Contexts(reply) => {
            let _ = reply.send(manager.contexts().map_err(DiscoveryError::Cluster));
        }
        Discover::Namespaces { context, reply } => match manager.cluster(&context).await {
            Ok(cluster) => {
                tokio::spawn(async move {
                    let _ = reply.send(cluster.namespaces().await.map_err(DiscoveryError::Api));
                });
            }
            Err(reason) => {
                let _ = reply.send(Err(DiscoveryError::Cluster(reason)));
            }
        },
        Discover::Targets {
            context,
            namespace,
            reply,
        } => match manager.cluster(&context).await {
            Ok(cluster) => {
                tokio::spawn(async move {
                    let _ = reply.send(
                        cluster
                            .targets(&namespace)
                            .await
                            .map_err(DiscoveryError::Api),
                    );
                });
            }
            Err(reason) => {
                let _ = reply.send(Err(DiscoveryError::Cluster(reason)));
            }
        },
    }
}

fn run<C: Connector>(
    connector: C,
    config: Config,
    mut inbox: tokio::sync::mpsc::UnboundedReceiver<Command>,
    shared: Arc<Mutex<Shared>>,
    notify: Notify,
) {
    // Already installed by someone else is fine: any provider will do.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime");
    runtime.block_on(async move {
        let mut manager = Manager::with_connector(config, connector);
        let mut statuses = manager.subscribe();
        let mut expired = manager
            .take_expired()
            .expect("the first and only taker of the expiry channel");

        // Copies the engine's statuses to `shared`; runs whenever the loop below waits.
        let copier_shared = Arc::clone(&shared);
        let copier_notify = Arc::clone(&notify);
        tokio::spawn(async move {
            while statuses.changed().await.is_ok() {
                let next = statuses.borrow_and_update().clone();
                let changed = {
                    let mut shared = lock(&copier_shared);
                    let before = std::mem::replace(&mut shared.statuses, next);
                    let after = &shared.statuses;
                    before.len() != after.len()
                        || after
                            .iter()
                            .any(|(id, now)| before.get(id).map(shown) != Some(shown(now)))
                };
                if changed {
                    copier_notify();
                }
            }
        });

        loop {
            tokio::select! {
                command = inbox.recv() => match command {
                    None | Some(Command::Shutdown) => break,
                    Some(Command::Replace(config)) => manager.replace_config(config).await,
                    Some(Command::Activate(id, held)) => {
                        activate(&mut manager, &shared, id, held).await
                    }
                    Some(Command::Deactivate(id)) => manager.deactivate(&id),
                    Some(Command::DeactivateAll) => manager.deactivate_all(),
                    Some(Command::Discover(question)) => discover(&mut manager, question).await,
                },
                Some(id) = expired.recv() => {
                    manager.deactivate(&id);
                    lock(&shared).expired.push(id);
                    notify();
                }
            }
        }
        manager.deactivate_all();
    });
}
