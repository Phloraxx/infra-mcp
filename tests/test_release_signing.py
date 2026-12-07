"""Test the release signer using the public RFC 8032 Ed25519 fixture."""
import hashlib
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location(
    "sign_release", Path(__file__).resolve().parents[1] / "scripts/sign-release.py",
)
signer = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(signer)
SEED = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
PUBLIC = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")


class ReleaseSigningTests(unittest.TestCase):
    def test_signature_authenticates_exact_bytes(self):
        manifest = b'{"version":"v0.2.4"}\n'
        signature = signer.sign_manifest(manifest, SEED, PUBLIC)
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            key = directory / "public.der"
            key.write_bytes(signer.PUBLIC_KEY_PREFIX + PUBLIC)
            signature_file = directory / "manifest.sig"
            signature_file.write_bytes(signature)
            message = directory / "manifest.json"
            command = ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin",
                       "-keyform", "DER", "-inkey", str(key), "-in", str(message),
                       "-sigfile", str(signature_file)]
            message.write_bytes(manifest)
            self.assertEqual(subprocess.run(command, capture_output=True).returncode, 0)
            message.write_bytes(manifest + b" ")
            self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)

    def test_mismatched_publisher_seed_is_refused(self):
        with self.assertRaisesRegex(ValueError, "pinned publisher key"):
            signer.sign_manifest(b"fixture", SEED, bytes(32))

    def test_asset_sidecars_are_checked_against_binary_bytes(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            for name in signer.expected_assets():
                binary = directory / name
                binary.write_bytes(name.encode())
                digest = hashlib.sha256(name.encode()).hexdigest()
                (directory / f"{name}.sha256").write_text(f"{digest}  {name}")
            self.assertEqual(len(signer.collect_assets(directory)), 14)
            (directory / "infra-windows-x86_64.exe").write_bytes(b"mismatched fixture")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                signer.collect_assets(directory)


if __name__ == "__main__":
    unittest.main()
