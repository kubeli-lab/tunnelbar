//! The Cloudflare account, the credentials, and `cloudflared` itself.

use super::*;

impl Workspace {
    // MARK: Cloudflare account

    /// Where an API call gets its credentials. The token typed in the settings wins, with the
    /// account chosen in the settings; without one, the login certificate's own token is used,
    /// with the account and the single zone the certificate was issued for. That token is read
    /// from the file at each call and never stored.
    pub(super) fn auth(&self, api_token: Option<&str>) -> Result<Auth> {
        if let Some(token) = typed(api_token) {
            let account = lock(&self.config).account_id.clone();
            if account.is_empty() {
                return Err(Error::NoAccount);
            }
            return Ok(Auth {
                token: token.to_owned(),
                account,
                zone: None,
            });
        }
        let creds = self.cli().cert_credentials().ok_or(Error::NoToken)?;
        Ok(Auth {
            token: creds.api_token().to_owned(),
            account: creds.account_id.clone(),
            zone: Some(creds.zone_id.clone()),
        })
    }

    /// An API call can be made: with the settings token (and a chosen account), or with the
    /// `cloudflared` login, which carries its own account and zone.
    pub fn credentials_ready(&self, api_token: Option<&str>) -> bool {
        if typed(api_token).is_some() {
            !lock(&self.config).account_id.is_empty()
        } else {
            self.cli().logged_in()
        }
    }

    pub fn set_account(&self, account_id: &str) -> Result<()> {
        self.edit(|config| {
            config.account_id = account_id.trim().to_owned();
            Ok(())
        })
    }

    /// The accounts the settings token can see. Without one, the login certificate's own account.
    pub fn fetch_accounts(&self, api_token: Option<&str>) -> Result<Vec<Account>> {
        if let Some(token) = typed(api_token) {
            return Ok(self.env.client.accounts(token)?);
        }
        let creds = self.cli().cert_credentials().ok_or(Error::NoToken)?;
        Ok(vec![Account {
            id: creds.account_id.clone(),
            name: String::new(),
        }])
    }

    /// The account's Tunnels. With the settings token, the account must be chosen (the only one is
    /// chosen by itself); the certificate implies it. When the certificate's token lacks a
    /// permission, `cloudflared tunnel list` can still say which Tunnels exist.
    pub fn list_remote(&self, api_token: Option<&str>) -> Result<Listing> {
        let token = typed(api_token);
        if token.is_none() && !self.cli().logged_in() {
            return Ok(Listing::NotConfigured);
        }
        let listed = (|| -> Result<Listing> {
            if token.is_some() && lock(&self.config).account_id.is_empty() {
                let mut accounts = self.fetch_accounts(token)?;
                if accounts.len() != 1 {
                    return Ok(Listing::NeedsAccount(accounts));
                }
                self.set_account(&accounts.remove(0).id)?;
            }
            let auth = self.auth(token)?;
            Ok(Listing::Api(
                self.env.client.tunnels(&auth.token, &auth.account)?,
            ))
        })();
        match listed {
            Err(_) if token.is_none() => {
                let tunnels = self.cli().list_tunnels()?;
                Ok(Listing::ViaCli(tunnels.into_iter().map(from_cli).collect()))
            }
            other => other,
        }
    }

    pub fn fetch_routes(
        &self,
        api_token: Option<&str>,
        tunnel_id: &str,
    ) -> Result<Vec<crate::api::Route>> {
        let auth = self.auth(api_token)?;
        Ok(self
            .env
            .client
            .routes(&auth.token, &auth.account, tunnel_id)?)
    }

    // MARK: cloudflared

    pub(super) fn cli(&self) -> crate::cli::Cli {
        self.env.cli(&lock(&self.config).cloudflared_path)
    }

    pub fn cli_status(&self) -> CliStatus {
        let cli = self.cli();
        let info = cli.login_info();
        CliStatus {
            installed: self
                .env
                .cloudflared(&lock(&self.config).cloudflared_path)
                .is_some(),
            logged_in: cli.logged_in(),
            account_id: info
                .as_ref()
                .map(|i| i.account_id.clone())
                .unwrap_or_default(),
            zone_id: info.as_ref().map(|i| i.zone_id.clone()).unwrap_or_default(),
            since_unix: info.map_or(0, |i| i.since_unix),
            cert_path: self.env.cert_path().display().to_string(),
        }
    }

    /// The account's Tunnels through the login certificate (no API token needed).
    pub fn cli_tunnels(&self) -> Result<Vec<ListedTunnel>> {
        Ok(self.cli().list_tunnels()?)
    }

    /// Runs `cloudflared tunnel login`: the browser opens and this returns once a domain was
    /// authorized (up to 5 minutes).
    pub fn cli_login(&self) -> Result<()> {
        Ok(self.cli().login()?)
    }

    /// Deletes `cert.pem`. Running tunnels are unaffected; creating or deleting one needs a new
    /// login.
    pub fn cli_logout(&self) -> Result<()> {
        Ok(self.cli().logout()?)
    }

    /// The path typed in the settings (empty = automatic lookup).
    pub fn set_cloudflared_path(&self, path: &str) -> Result<()> {
        self.edit(|config| {
            config.cloudflared_path = path.trim().to_owned();
            Ok(())
        })?;
        self.sync_binary();
        Ok(())
    }

    /// Downloads the latest `cloudflared` from Cloudflare's GitHub release, checks it and keeps it
    /// next to this app's config. Returns its version line.
    pub fn install_cloudflared(&self) -> Result<String> {
        let version = Installer::official()?.install(&self.env.bin_dir())?;
        self.sync_binary();
        Ok(version)
    }

    /// Points the supervisor at the `cloudflared` the settings now resolve to.
    fn sync_binary(&self) {
        let configured = lock(&self.config).cloudflared_path.clone();
        let bin = self.env.cloudflared(&configured).unwrap_or_default();
        lock(&self.supervisor).set_binary(bin);
    }
}

fn from_cli(t: ListedTunnel) -> RemoteTunnel {
    RemoteTunnel {
        id: t.id,
        name: t.name,
        health: if t.connections > 0 {
            crate::api::Health::Healthy
        } else {
            crate::api::Health::Inactive
        },
        remotely_managed: false,
        created_at: t.created_at,
    }
}
