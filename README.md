# Infra MCP

Manage your own devices from one Rust gateway. Agents connect out over WebSockets; the gateway serves an embedded dashboard and exposes 14 tools over MCP.

[![CI](https://github.com/Phloraxx/infra-mcp/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Phloraxx/infra-mcp/actions/workflows/ci.yml) · [Published builds](https://github.com/Phloraxx/infra-mcp/releases/latest) · [Release checks](docs/RELEASE.md)

![Infra MCP sign-in screen rendered from the embedded dashboard](docs/sign-in.webp)

## Release targets

| Component | Release targets |
| --- | --- |
| Agent and CLI | Linux, macOS and Windows · x86-64 and ARM64 on each |
| Gateway | Linux · x86-64 and ARM64 |

Android belongs to the [legacy implementation](docs/MIGRATION.md), not the current release matrix.

## How the pieces fit

```mermaid
flowchart LR
    UI[Embedded dashboard] --> G[Gateway]
    C[MCP client] -->|HTTP| G
    G --- D[(SQLite)]
    A[Device agent] -->|Outbound WebSocket| G
    L[Local CLI] --> A
```

The CLI manages a local agent. The agent connects to the gateway, so each computer does not need its own inbound web service. The dashboard ships in the gateway binary.

## Features

- **Single-purpose device control:** Exposes 14 MCP tools (`devices`, `exec`, `files`, `search`, `processes`, `jobs`, `terminal`, `transfer`, `copy`, `system`, `network`, `services`, `containers`, `git`) over Streamable HTTP (`/mcp`).
- **Device agents:** Cross-platform `infra-agent` + `infra` CLI with Ed25519 device identity, `socket2` TCP keepalives, jittered WebSocket reconnect, and Windows `CREATE_NO_WINDOW` child execution.
- **OAuth 2.1 + CIMD + revocation:** Supports Client ID Metadata Documents (`https://...` `client_id`), dynamic client registration, PKCE S256, and SQLite-backed OAuth client/token revocation from the dashboard.
- **1-command onboarding & clean removal:** Gateway serves `/install.sh` and `/install.ps1` with its `wss://<host>/agent` endpoint. Deleting a device revokes it, clears its gateway DB records, and sends `Decommission` to online agents.

## Documentation

- [Architecture](docs/ARCHITECTURE.md) — crates, protocol, MCP surface, OAuth, and agent connectivity.
- [Deployment](docs/DEPLOYMENT.md) — systemd user unit, Docker Compose, reverse proxy / Cloudflare Tunnel, and backups.
- [Migration from v1 (`infra-mcp-legacy`)](docs/MIGRATION.md) — repository consolidation and v1 → v2 changes.

## Quick start (Docker)

1. Copy `.env.example` to `.env`. Set `INFRA_ALLOWED_HOSTS` if needed. On Linux, prepare a dedicated `./data` directory writable by container UID 10001 **before** provisioning. See [deployment](docs/DEPLOYMENT.md).
2. Provision owner credentials:
   ```sh
   printf '%s\n' 'your-strong-password' | docker compose run --rm -T infra-gateway infra-gateway init-auth /data/owner-auth.json admin https://infra.example.com
   ```
3. Run `docker compose up -d --build` behind Cloudflare Tunnel, Traefik, or Caddy.
4. Open the dashboard, click **Add a device**, and run the one-line install command on each machine.

## License

[MIT](LICENSE) — Copyright (c) 2026 Sourav P Bijoy.
