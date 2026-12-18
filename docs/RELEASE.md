# From source to a published build

**Release boundary:** [v0.2.3](https://github.com/Phloraxx/infra-mcp/releases/tag/v0.2.3) shipped binaries and SHA-256 sidecars. The signed manifest and transactional schema migrations were added after that tag. A version in `Cargo.toml` is not proof of publication.

1. Confirm the candidate commit is on `main`, the workspace version matches the intended tag and all CI checks pass. Run `python3 -m unittest discover -s tests -p test_release_signing.py` with Python 3.11+ and OpenSSL 3.
2. Dispatch [Release binaries](../.github/workflows/release.yml) on the candidate. Require six successful build jobs and all verification jobs. A branch run skips publication and does **not** test production signing.
3. The repository owner must provision the existing publisher's matching `INFRA_RELEASE_SIGNING_KEY_B64` in Actions settings before tagging. Keep the pinned publisher unchanged. Do not put signing material in an issue, log or commit.
4. Publish only from the reviewed commit using its version tag. Confirm the tag job publishes 14 binaries, their 14 SHA-256 sidecars, `infra-release.json` and `infra-release.json.sig`.
5. Check the manifest version and source commit against the tag, verify the signed asset set with the pinned updater in an isolated test installation, and record the result before rollout. If verification fails, stop and retain the previous known-good build.
