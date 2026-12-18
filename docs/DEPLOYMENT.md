# Deployment

## Systemd User Service (Linux Host)

Production runs `infra-gateway` bound to loopback (`127.0.0.1:18883`) behind Cloudflare Tunnel (`infra.drbijoy.in`).

1. Build the release binary:
   ```sh
   cargo build --release --locked -p infra-gateway
   install -m 0700 target/release/infra-gateway ~/.local/share/infra-gateway/infra-gateway
   ```
2. Provision owner credentials if not already present:
   ```sh
   printf '%s\n' 'your-strong-password' | ~/.local/share/infra-gateway/infra-gateway \
     init-auth ~/.local/share/infra-gateway/owner-auth.json admin https://infra.drbijoy.in
   ```
3. Install the systemd user unit from [`deploy/systemd/infra-gateway.service`](../deploy/systemd/infra-gateway.service):
   ```sh
   mkdir -p ~/.config/systemd/user
   cp deploy/systemd/infra-gateway.service ~/.config/systemd/user/infra-gateway.service
   systemctl --user daemon-reload
   systemctl --user enable --now infra-gateway.service
   ```

## Reverse Proxy / Cloudflare Tunnel

- Ensure the reverse proxy or Cloudflare Tunnel forwards `https://infra.drbijoy.in` to `http://127.0.0.1:18883` with WebSocket support enabled (`/agent` and `/mcp`).
- When using a remote-managed Cloudflare Tunnel (`config_src: cloudflare`), keep `~/.cloudflared/config.yml` and the Cloudflare Zero Trust dashboard ingress rules aligned so a tunnel restart or edit never drops the route.

## Backups

Back up the SQLite database using SQLite's online `.backup` command (do not copy raw WAL files while active) alongside `infra.db.oauth-key`, `owner-auth.json` and the agent state directory (`config.json` / `identity.json`).

On `oracle-vm`, `important-backup.py` runs nightly (`cron 15 5 * * *`), takes an online SQLite snapshot + `PRAGMA quick_check` of `~/.local/share/infra-gateway/infra.db`, stages `owner-auth.json`, `~/.infra-v2/{config.json,identity.json}`, `~/.config/systemd/user/`, and `~/.cloudflared/`, seals with AES-256-CBC PBKDF2, and uploads to Backblaze B2 (`dokploy-backupsss/important/`).


On Unix, point `INFRA_DB_PATH` into a dedicated gateway data directory owned by the gateway user. The gateway sets that directory to mode 0700 and the database, SQLite sidecars and local OAuth key to 0600. For a container bind mount, give UID 10001 ownership of the mount contents before startup. On Windows, restrict the directory ACL to the gateway account.

The first startup after upgrading a database that stored the OAuth key creates `<db-path>.oauth-key`, removes the old key and revokes existing OAuth sessions. Reauthorize connected MCP clients. Changing the dashboard password also clears pending authorization codes and revokes OAuth sessions. Device identities stay paired. Legacy shared credentials are accepted only for existing, active devices without a public key. Pair those devices with a current agent before removing the shared credential.

Recursive permanent deletion requires a matching `confirm_path`, an absolute target, and a current agent with recursive deletion safeguards. Deletion targets and results appear in Activity and its API.

## Signed releases

For the v0.2.4 release line onward, the [release checklist](RELEASE.md) applies. The release workflow runs the cross-platform CI checks, embeds the publisher key from `scripts/release-publisher-key.txt` in each updater build, and signs the verified asset set before publishing. It requires the matching Ed25519 seed in the repository Actions secret `INFRA_RELEASE_SIGNING_KEY_B64`. Provision that secret through GitHub's secret settings. A missing or mismatched seed stops publication.

A fresh installation uses the bootstrap trust model of its installer. Updates from publisher-pinned builds require the signature in addition to the asset digests. Keep the existing publisher key when rolling out to enrolled devices that already pin it.


## Operating checks

`GET /healthz` reports process liveness and the protocol and gateway epoch. It does not test storage, backup freshness or a device round trip. A successful build does not update a running systemd service. Record the installed version separately from the GitHub release tag.

Before a recovery rehearsal, confirm the backup manifest contains the database, its matching OAuth key and the configuration listed above. Restore into an isolated, disposable directory, verify SQLite integrity and check a matching gateway build starts there without contacting enrolled devices. Record the archive date, elapsed recovery time and acceptance results; never overwrite the live directory during a drill.
