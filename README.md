# Infra v2

Single-owner, device-control-only MCP gateway and silent cross-platform device agent in Rust.

## What changed in v2
- **Device control only:** Removed `desktop`, `android-agent`, and `hermes_bridge` so the gateway does one job cleanly alongside aggregators like `mcp-gateway`.
- **Single Docker gateway:** Multi-stage `Dockerfile` + `docker-compose.yml` binding loopback/reverse proxy (`127.0.0.1:8080`) with one `/data` volume for `infra-v2.db` and `owner-auth.json`.
- **Silent Windows & sleep/wake-hardened agents:** `infra-agent` runs as a GUI-subsystem Windows binary with `CREATE_NO_WINDOW` on all child shells/workers, and uses `socket2` TCP keepalives + `MissedTickBehavior::Skip` WebSocket pings with jittered reconnect.
- **OAuth 2.1 + CIMD + revocation:** Supports Client ID Metadata Documents (`https://...` `client_id`), PKCE S256, and SQLite-backed OAuth client/token revocation from the dashboard.
- **1-command onboarding and clean delete:** Serving `/install.sh` and `/install.ps1` automatically injects the gateway's `wss://<host>/agent` endpoint. Deleting a device revokes it, clears DB records, and sends `Decommission` to online agents so they uninstall locally.

## Quick start (Docker)
1. Copy `.env.example` to `.env` and set `INFRA_ALLOWED_HOSTS` if needed.
2. Provision owner credentials: `printf '%s\n' 'your-strong-password' | docker compose run --rm -T infra-gateway infra-gateway init-auth /data/owner-auth.json admin https://infra.example.com`.
3. Run `docker compose up -d --build` behind Cloudflare Tunnel, Traefik, or Caddy.
4. Open your dashboard, click **Add a device**, and run the one-line install command on each machine.
