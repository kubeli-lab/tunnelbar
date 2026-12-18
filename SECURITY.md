# Security policy

## Supported versions

Only the latest release gets security fixes. TunnelBar is below 1.0: update to the newest version before
reporting a problem.

## Reporting a vulnerability

**Do not open a public issue.** Report it privately through GitHub:
<https://github.com/kubeli-lab/tunnelbar/security/advisories/new>

Include what you did, what you expected, what happened, the TunnelBar version (the release you installed) and your macOS version. A proof of concept helps. Do not send a real API token or a
real `cert.pem`: a redacted value is enough.

This is a small project run in spare time. You can expect an answer within a few days, a fix or a decision
within a few weeks, and credit in the release notes unless you prefer not to be named. Please give us the time
to ship a fix before you publish.

## What matters most here

TunnelBar handles a Cloudflare API token, the login certificate (`~/.cloudflared/cert.pem`) and tunnel run
tokens, and it starts programs. These are the areas where a report is most useful:

- **Secrets.** The API token lives in `~/.config/tunnelbar/token` (mode 0600). It must never reach a log, an
  error message, a command line, the config file or a crash report. Run tokens go through the `TUNNEL_TOKEN`
  environment variable or, in a cluster, through standard input into a Secret.
- **Command injection.** A saved tunnel is validated before it reaches the `cloudflared` or `kubectl` command
  line (no value starting with `-`, `http(s)://` targets for Quick tunnels, strict hostnames and namespaces).
- **Downloaded `cloudflared`.** It is fetched from the official release and checked against the digest in the
  release notes before it replaces anything.
- **Exposure by omission.** A Domain tunnel without a Cloudflare Access application must not start unless it
  was made public on purpose.

## Known limits, not vulnerabilities

- The app is signed ad hoc and is not notarized: macOS asks you to allow it after each install or update (see the README).
- A Quick tunnel without an allowed email is open to anyone who has its address. That is how
  `trycloudflare.com` tunnels work.
- Anyone who can read your home directory can read the API token file. Use a token limited to the account
  and the permissions listed in the [user guide](docs/guide.md).
