# Architecture

Infra MCP consists of a single Rust gateway (`infra-gateway`), a cross-platform background daemon (`infra-agent`), and a lifecycle CLI (`infra`).

## Workspace Crates

| Crate | Purpose |
|---|---|
| `crates/gateway` | Axum HTTP/WebSocket server, Streamable HTTP MCP endpoint (`/mcp`), OAuth 2.1 + CIMD authorization server, embedded web dashboard, SQLite store. |
| `crates/agent` | Outbound WebSocket client (`wss://<host>/agent`), Ed25519 challenge-response auth, durable jobs, PTY terminal sessions, chunked file transfers, and host/Docker/Git/systemd operations. |
| `crates/cli` | Native `infra` CLI (`install`, `setup`, `activate`, `status`, `doctor`, `repair`, `reconnect`, `update`, `uninstall`) and startup registration (`systemd`, `launchd`, Windows Task Scheduler/Registry). |
| `crates/protocol` | Wire message schema (`PROTOCOL_VERSION = 1`), Ed25519 signing helpers, and capability definitions. |
| `crates/local-state` | Local `config.json`, `runtime.json`, and signed readiness receipts (`~/.infra-v2` by default, override via `--state-dir` or `INFRA_STATE_DIR`). |
| `crates/platform` | Bounded subprocess execution (`CREATE_NO_WINDOW` on Windows) and keyring/file-fallback secret storage. |

## MCP Surface (14 Tools)

`devices`, `exec`, `files`, `search`, `processes`, `jobs`, `terminal`, `transfer`, `copy`, `system`, `network`, `services`, `containers`, `git`.

## Security & Authentication

- **MCP Clients:** Authenticated via OAuth 2.1 (PKCE `S256`) supporting both CIMD (`https://...` metadata URL) and DCR (`/oauth/register`), with token/client revocation from the dashboard (`/api/oauth/clients/revoke`).
- **Devices:** Pair via dashboard enrollment code or signed pair request, then authenticate each WebSocket session using Ed25519 challenge-response (`PROTOCOL_VERSION = 1`).
- **Dashboard:** Owner password auth (`owner-auth.json`, Argon2id) with HTTP-only session cookies and CSRF protection.
