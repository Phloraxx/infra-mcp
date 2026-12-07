# Infra MCP

Single-owner, device-control-only MCP gateway and cross-platform device agent in Rust.

## Overview

- **Single-purpose device control:** Exposes 14 MCP tools (`devices`, `exec`, `files`, `search`, `processes`, `jobs`, `terminal`, `transfer`, `copy`, `system`, `network`, `services`, `containers`, `git`) over Streamable HTTP (`/mcp`).
- **Silent, resilient device agents:** Cross-platform `infra-agent` + `infra` CLI with Ed25519 device identity, `socket2` TCP keepalives, jittered WebSocket reconnect, and Windows `CREATE_NO_WINDOW` child execution.
- **OAuth 2.1 + CIMD + revocation:** Supports Client ID Metadata Documents (`https://...` `client_id`), dynamic client registration, PKCE S256, and SQLite-backed OAuth client/token revocation from the dashboard.
- **1-command onboarding & clean removal:** Gateway serves `/install.sh` and `/install.ps1` with its `wss://<host>/agent` endpoint. Deleting a device revokes it, clears its gateway DB records, and sends `Decommission` to online agents.

## Documentation

- [Architecture](docs/ARCHITECTURE.md) — crates, protocol, MCP surface, OAuth, and agent connectivity.
- [Deployment](docs/DEPLOYMENT.md) — systemd user unit, Docker Compose, reverse proxy / Cloudflare Tunnel, and backups.
- [Migration from v1 (`infra-mcp-legacy`)](docs/MIGRATION.md) — repository consolidation and v1 → v2 changes.

## Quick start (Docker)

1. Copy `.env.example` to `.env` and set `INFRA_ALLOWED_HOSTS` if needed.
2. Provision owner credentials:
   ```sh
   printf '%s\n' 'your-strong-password' | docker compose run --rm -T infra-gateway infra-gateway init-auth /data/owner-auth.json admin https://infra.example.com
   ```
3. Run `docker compose up -d --build` behind Cloudflare Tunnel, Traefik, or Caddy.
4. Open the dashboard, click **Add a device**, and run the one-line install command on each machine.

## License

[MIT](LICENSE) — Copyright (c) 2026 Sourav P Bijoy.
