#!/usr/bin/env python3
"""Produce an Ed25519-signed manifest for the checked-out Infra release."""
import argparse
import base64
import hashlib
import hmac
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    "linux-x86_64", "linux-aarch64", "macos-x86_64",
    "macos-aarch64", "windows-x86_64", "windows-aarch64",
)
# PKCS #8 Ed25519 PrivateKeyInfo prefix for a 32-byte seed.
PRIVATE_KEY_PREFIX = bytes.fromhex("302e020100300506032b657004220420")
PUBLIC_KEY_PREFIX = bytes.fromhex("302a300506032b6570032100")


def expected_assets():
    assets = {
        f"{component}-{target}" + (".exe" if target.startswith("windows-") else "")
        for target in TARGETS for component in ("infra", "infra-agent")
    }
    assets.update(f"infra-gateway-{target}" for target in TARGETS if target.startswith("linux-"))
    return assets


def collect_assets(directory):
    expected = expected_assets()
    names = {path.name for path in directory.iterdir()}
    checksums = {name + ".sha256" for name in expected}
    if names != expected | checksums:
        missing = sorted((expected | checksums) - names)
        unexpected = sorted(names - (expected | checksums))
        raise ValueError(f"unexpected release file set; missing={missing}, extra={unexpected}")
    result = {}
    for name in sorted(expected):
        asset = directory / name
        sidecar = directory / (name + ".sha256")
        for path in (asset, sidecar):
            if path.is_symlink() or not path.is_file() or path.stat().st_size == 0:
                raise ValueError(f"missing, empty or non-regular release file: {path.name}")
        with asset.open("rb") as source:
            actual = hashlib.file_digest(source, "sha256").hexdigest()
        if sidecar.read_text(encoding="ascii").split() != [actual, name]:
            raise ValueError(f"checksum mismatch for {name}")
        result[name] = actual
    return result


def sign_manifest(manifest, seed, public_key):
    if len(seed) != 32 or len(public_key) != 32:
        raise ValueError("publisher seed and public key must be 32 bytes")
    with tempfile.TemporaryDirectory(prefix="infra-release-sign-") as temp:
        directory = Path(temp)
        key_path = directory / "key.der"
        with os.fdopen(os.open(key_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as key:
            key.write(PRIVATE_KEY_PREFIX + seed)
        actual = subprocess.run(
            ["openssl", "pkey", "-inform", "DER", "-in", str(key_path), "-pubout", "-outform", "DER"],
            check=True, capture_output=True,
        ).stdout
        if not hmac.compare_digest(actual, PUBLIC_KEY_PREFIX + public_key):
            raise ValueError("signing secret does not match the pinned publisher key")
        message_path = directory / "manifest.json"
        message_path.write_bytes(manifest)
        return subprocess.run(
            ["openssl", "pkeyutl", "-sign", "-rawin", "-keyform", "DER",
             "-inkey", str(key_path), "-in", str(message_path)],
            check=True, capture_output=True,
        ).stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", required=True, type=Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--release-index", required=True, type=int)
    args = parser.parse_args()
    try:
        with (ROOT / "Cargo.toml").open("rb") as cargo:
            version = tomllib.load(cargo)["workspace"]["package"]["version"]
        if args.version != f"v{version}":
            raise ValueError(f"release tag must match workspace version v{version}")
        if not re.fullmatch("[a-f0-9]{40}", args.source_commit) or args.release_index < 1:
            raise ValueError("a full source commit SHA and positive release index are required")
        secret = os.environ.get("INFRA_RELEASE_SIGNING_KEY_B64")
        if not secret:
            raise ValueError("INFRA_RELEASE_SIGNING_KEY_B64 is missing")
        seed = base64.b64decode(secret.strip(), validate=True)
        public_key = base64.b64decode((ROOT / "scripts/release-publisher-key.txt").read_text().strip(), validate=True)
        assets = collect_assets(args.directory)
        manifest = (json.dumps({
            "version": args.version, "source_commit": args.source_commit,
            "release_index": args.release_index, "assets": assets,
        }, sort_keys=True, separators=(",", ":")) + "\n").encode()
        signature = sign_manifest(manifest, seed, public_key)
        (args.directory / "infra-release.json").write_bytes(manifest)
        (args.directory / "infra-release.json.sig").write_bytes(base64.b64encode(signature) + b"\n")
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Signed {args.version} with {len(assets)} verified assets.")


if __name__ == "__main__":
    main()
