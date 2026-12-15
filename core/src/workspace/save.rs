//! Saving a Tunnel, new or edited, whatever its kind.

use super::*;

impl Workspace {
    // MARK: Saving

    /// Saves a Tunnel, whatever its kind and whether it is new or edited. `draft` is what a form
    /// holds: it is normalized here. Creating a Managed or a driven Named Tunnel makes it in
    /// Cloudflare first, and undoes that when it cannot be recorded. Editing a Managed Tunnel
    /// updates Cloudflare step by step (service, then who may enter), recording each step once it
    /// succeeded, so a failure in the second leaves the first applied *and* saved.
    pub fn save(&self, api_token: Option<&str>, draft: TunnelSpec) -> Result<Saved> {
        let existing = self.find(&draft.id).ok();
        let mut spec = draft.normalized();
        match &existing {
            None => {
                // What Cloudflare creates is not the caller's to say.
                spec.remote = Default::default();
                spec.config_path.clear();
            }
            Some(old) => {
                if old.kind != spec.kind && (spec.kind == Kind::Managed || old.remote_backed()) {
                    return Err(Error::Invalid("a tunnel's kind cannot change".into()));
                }
                spec.remote = old.remote.clone();
                spec.config_path = old.config_path.clone();
                if old.remote_backed() {
                    // Created in Cloudflare under these: they no longer change here.
                    spec.name = old.name.clone();
                    spec.hostname = old.hostname.clone();
                    spec.k8s = old.k8s.clone();
                }
            }
        }
        match (existing, spec.kind) {
            (None, Kind::Managed) => self.create_managed(api_token, spec),
            (None, Kind::Named) => self.create_named(spec),
            (Some(old), Kind::Managed) => self.edit_managed(api_token, old, spec),
            (Some(old), Kind::Named) if old.is_driven() => self.edit_named(old, spec),
            _ => {
                self.commit(spec.clone())?;
                Ok(Saved {
                    spec,
                    restart_needed: false,
                })
            }
        }
    }

    fn create_managed(&self, api_token: Option<&str>, spec: TunnelSpec) -> Result<Saved> {
        spec.validate()?;
        spec.check_access()?;
        let auth = self.auth(api_token)?;
        let client = &self.env.client;
        let created = manage::create(
            client,
            &auth.token,
            &auth.account,
            auth.zone.as_deref(),
            &spec,
        )?;
        if let Err(e) = self.commit(created.clone()) {
            // The Tunnel exists in Cloudflare but could not be recorded: do not leave it orphaned.
            let _ = manage::delete(client, &auth.token, &created);
            return Err(e);
        }
        Ok(Saved {
            spec: created,
            restart_needed: false,
        })
    }

    fn edit_managed(
        &self,
        api_token: Option<&str>,
        old: TunnelSpec,
        spec: TunnelSpec,
    ) -> Result<Saved> {
        spec.validate()?;
        let client = &self.env.client;
        let mut current = old;
        if spec.target != current.target {
            let auth = self.auth(api_token)?;
            manage::update_service(client, &auth.token, &spec, &spec.target)?;
            current.target = spec.target.clone();
            self.commit(current.clone())?;
        }
        if spec.allowed_mail != current.allowed_mail || spec.public != current.public {
            spec.check_access()?;
            let auth = self.auth(api_token)?;
            let mut next = current.clone();
            next.allowed_mail = spec.allowed_mail.clone();
            next.public = spec.public;
            next.remote.access_app_id =
                manage::protect(client, &auth.token, &next, &next.allowed_mail)?;
            current = next;
            self.commit(current.clone())?;
        }
        if spec.idle_minutes != current.idle_minutes {
            current.idle_minutes = spec.idle_minutes;
            self.commit(current.clone())?;
        }
        Ok(Saved {
            spec: current,
            restart_needed: false,
        })
    }

    fn create_named(&self, spec: TunnelSpec) -> Result<Saved> {
        // Validated as a driven tunnel with a placeholder id: the real one exists after `create`.
        let mut probe = spec.clone();
        probe.remote.tunnel_id = "0".into();
        probe.validate()?;
        let cli = self.cli();
        let created = cli::create_named(&cli, &spec.name, &spec.hostname, &spec.target)?;
        let mut spec = spec;
        spec.remote.tunnel_id = created.tunnel_id.clone();
        spec.config_path = created.config_path.display().to_string();
        if let Err(e) = self.commit(spec.clone()) {
            let _ = cli.delete_tunnel(&created.tunnel_id);
            cli.remove_files(&created.tunnel_id);
            return Err(e);
        }
        Ok(Saved {
            spec,
            restart_needed: false,
        })
    }

    fn edit_named(&self, old: TunnelSpec, spec: TunnelSpec) -> Result<Saved> {
        spec.validate()?;
        let mut current = old;
        let moved = spec.target != current.target;
        if moved {
            self.cli()
                .write_config(&current.remote.tunnel_id, &current.hostname, &spec.target)?;
            current.target = spec.target.clone();
        }
        current.idle_minutes = spec.idle_minutes;
        self.commit(current.clone())?;
        let running = lock(&self.supervisor)
            .status(&current.id)
            .is_some_and(|s| s.state.is_active());
        Ok(Saved {
            spec: current,
            restart_needed: moved && running,
        })
    }
}
