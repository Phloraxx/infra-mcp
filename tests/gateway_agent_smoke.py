"""Exercise the built gateway and agent on loopback with disposable state."""

import json
import os
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

root = Path(__file__).resolve().parents[1]
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
with tempfile.TemporaryDirectory(prefix="infra-smoke-") as workspace:
    tmp = Path(workspace)
    with socket.socket() as tcp:
        tcp.bind(("127.0.0.1", 0))
        port = tcp.getsockname()[1]
    token = "local-fixture-only-admin-token-0123456789"
    base = f"http://127.0.0.1:{port}"
    env = {k: v for k, v in os.environ.items() if not k.startswith("INFRA_")}
    env.update(INFRA_GATEWAY_BIND=f"127.0.0.1:{port}", INFRA_DB_PATH=str(tmp / "db" / "infra.db"),
               INFRA_ADMIN_TOKEN=token, INFRA_GATEWAY_URL=f"ws://127.0.0.1:{port}/agent",
               INFRA_DEVICE_NAME="hardening-smoke-fixture", XDG_DATA_HOME=str(tmp / "xdg"),
               DBUS_SESSION_BUS_ADDRESS="unix:path=" + str(tmp / "no-dbus"))
    def http(path, body=None, extra=None):
        headers = {"Authorization": f"Bearer {token}", "Accept": "application/json, text/event-stream"}
        if body is not None:
            headers["Content-Type"] = "application/json"
        if extra:
            headers.update(extra)
        request = urllib.request.Request(
            base + path, headers=headers,
            data=None if body is None else json.dumps(body).encode(),
        )
        with opener.open(request, timeout=6) as response:
            if response.headers.get_content_type() == "text/event-stream":
                for line in response:
                    if line.startswith(b"data:"):
                        return json.loads(line[5:])
            raw = response.read()
            try:
                return json.loads(raw)
            except ValueError:
                return raw.decode()
    def wait_for(get, check):
        until = time.monotonic() + 20
        while time.monotonic() < until:
            try:
                value = get()
                if check(value):
                    return value
            except (OSError, urllib.error.HTTPError):
                pass
            time.sleep(0.15)
        raise RuntimeError("local fixture did not become ready")
    def mcp(method, params, request_id):
        return http("/mcp", {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params},
                    {"MCP-Protocol-Version": "2025-11-25"})
    def files(action, **fields):
        message = mcp("tools/call", {"name": "files", "arguments": {"device": device, "action": action, **fields}}, 2)
        if "error" in message:
            raise RuntimeError(message["error"])
        return message["result"]["structuredContent"]
    agent = None
    with (tmp / "gateway.log").open("w+") as gateway_log, (tmp / "agent.log").open("w+") as agent_log:
        gateway = subprocess.Popen([root / "target/debug/infra-gateway"], env=env, stdout=gateway_log, stderr=gateway_log)
        try:
            wait_for(lambda: http("/healthz"), lambda v: v is not None)
            code = http("/api/enrollments", {})["code"]
            agent = subprocess.Popen([root / "target/debug/infra-agent", "--state-dir", tmp / "agent-state"],
                                     env=dict(env, INFRA_ENROLLMENT_CODE=code), stdout=agent_log, stderr=agent_log)
            devices = wait_for(lambda: http("/api/devices"), lambda rows: any(row["online"] for row in rows))
            device = next(row["device_id"] for row in devices if row["online"])
            init = mcp("initialize", {"protocolVersion":"2025-11-25", "capabilities": {},
                                      "clientInfo":{"name":"isolated-smoke","version":"1"}}, 1)
            assert "result" in init, init
            work = tmp / "target"
            work.mkdir()
            fixture = work / "file"
            fixture.write_text("old")
            fixture.chmod(0o600)
            assert files("exact_edit", path=str(fixture), old="old", new="new")["status"] == "ok"
            assert fixture.read_text() == "new" and fixture.stat().st_mode & 0o777 == 0o600
            assert files("delete_permanent", path=str(work), recursive=True)["error_code"] == "invalid_argument"
            assert work.exists()
            assert files("delete_permanent", path=str(work), recursive=True, confirm_path=str(work))["status"] == "ok"
            assert not work.exists()
            audit = http("/api/activity")
            assert any(row.get("target_path") == str(work) and row.get("outcome") == "ok" for row in audit), audit
            print("Signed enrollment, MCP file editing and mode preservation, recursive-delete confirmation, and audit passed with real binaries.")
        except Exception:
            for log in [gateway_log,agent_log]:
                log.seek(0)
                print(log.read())
            raise
        finally:
            for process in [agent, gateway]:
                if process is None or process.poll() is not None:
                    continue
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
