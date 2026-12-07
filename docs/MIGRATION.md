# Migration from v1 (`infra-mcp-legacy`)

In December 2026, the simplified v2 codebase (`Phloraxx/infra-v2`) became the canonical `Phloraxx/infra-mcp` repository, and the original v1 codebase was archived at [`Phloraxx/infra-mcp-legacy`](https://github.com/Phloraxx/infra-mcp-legacy).

## What Changed Between v1 and v2

- **Focused device-control scope:** Removed gateway-coupled `desktop`, `memory`/`mnemosyne_bridge` (moved to standalone `chamber-memory`), async `copy.start`/`copy.status`/`copy.cancel` queue, and the legacy TypeScript/Android subprojects from the gateway repo.
- **Restored `search` and `git` MCP tools:** Canonical `infra-mcp` exposes 14 focused tools (`devices`, `exec`, `files`, `search`, `processes`, `jobs`, `terminal`, `transfer`, `copy`, `system`, `network`, `services`, `containers`, `git`).
- **OAuth 2.1 + CIMD + revocation:** Added Client ID Metadata Documents (`https://...`) and dashboard-driven OAuth client/token revocation backed by SQLite.
- **Resilient agents:** Added `socket2` TCP keepalives, `MissedTickBehavior::Skip` heartbeats, silent Windows GUI-subsystem execution (`CREATE_NO_WINDOW`), and clean `Decommission` uninstall handling.
- **Single-binary gateway + embedded dashboard:** Removed separate Node/TypeScript runtime components.

## Wire Compatibility

Both v1 and v2 use `PROTOCOL_VERSION = 1` with Ed25519 device identities. Existing v1 agents (`0.1.0`, `0.1.1-rc.2`, and Android `0.3.4-lab`) remain wire-compatible with the canonical gateway without re-pairing.
