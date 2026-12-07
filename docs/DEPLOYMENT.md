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

Back up the SQLite database using SQLite's online `.backup` command (do not copy raw WAL files while active) alongside `owner-auth.json` and the agent state directory (`config.json` / `identity.json`).

On `oracle-vm`, `important-backup.py` runs nightly (`cron 15 5 * * *`), takes an online SQLite snapshot + `PRAGMA quick_check` of `~/.local/share/infra-gateway/infra.db`, stages `owner-auth.json`, `~/.infra-v2/{config.json,identity.json}`, `~/.config/systemd/user/`, and `~/.cloudflared/`, seals with AES-256-CBC PBKDF2, and uploads to Backblaze B2 (`dokploy-backupsss/important/`).
