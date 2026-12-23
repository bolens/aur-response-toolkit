# Contributing

[Documentation](docs/README.md)

## Setup

```console
git config core.hooksPath .githooks
cargo build --locked
```

## Required checks

```console
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

CI runs the same checks on Ubuntu and executes the test suite in an Arch Linux
container.

## Building with Rattle

[Rattle](https://github.com/anthropics/rattle) compiles the same source and
proves it memory-safe. This needs x86-64 Linux with AVX2, Bazelisk installed as
`bazel`, and a Rattle checkout whose `./bootstrap.sh` has finished, which takes
hours. Put its folder in `user.bazelrc`, which Git ignores:

```text
common --override_module=rattle=/path/to/rattle/rattle
```

```console
bazel test //:response //:aur_response_test
AUR_RESPONSE_TEST_BINARY=$PWD/bazel-bin/response cargo test --locked --test native_cli
```

The first command fails unless every function in `src/` is proved free of
undefined behavior. It doesn't prove that a scan's result is right, and a panic
can still end the program. `foreign/system.rs` starts processes and reads the
time zone, which Rattle can't do. rustc compiles it, and the proof assumes that
its functions are safe to call. `bazel-bin/response.verdict.axioms` lists them.
Unit tests that need `tempfile` run only under Cargo.

The `linux-x86_64` release archive has Rattle's build, as one static file. It
needs a CPU with AVX2 (Intel Haswell, AMD Zen or newer) and says so on an older
one, where a build with Cargo works. The Arch package compiles the source with
Cargo. CI builds and tests both. It takes Rattle from an image, which
[bolens/crossroam](https://github.com/bolens/crossroam/tree/main/tools/rattle)
describes, because Rattle has no releases. Rattle is an unaudited research
preview, and its authors advise against using it in production or to verify
malicious code.

## Release checklist

1. Align `VERSION`, `BUILD.bazel`, `Cargo.toml`, `Cargo.lock`, `PKGBUILD`, `.SRCINFO`, and the
   changelog release heading in the release PR. Set the release source checksum
   to `SKIP` in both packaging files. Never carry the previous tag's checksum
   into a new version.
2. Run the required checks and a local release build. For a native packaging
   smoke test, stage `package()` against `target/release/aur-response`; the
   GitHub tag archive does not exist before tagging. Verify the staged package
   includes `data/integrity.toml` and that a local scan can validate the bundled
   campaign data.
3. Merge the release PR only after all required GitHub checks pass.
4. Confirm checks pass on the exact merged `main` commit, then create a signed
   annotated `vX.Y.Z` tag on that commit and push only that tag.
5. With `WOODPECKER_PUBLISHING=true`, follow native Woodpecker validation, build
   and publication, then the retained Release packaging merge coordinator. The
   legacy Release publisher runs only when publication is disabled. Verify the
   native archive, checksums and packaging PR as described in the
   [delivery contract](docs/woodpecker-publishing.md#release-transaction).
6. Confirm the packaging PR passes CI and merges. If automation fails, run
   `python3 scripts/ci/update-release-packaging.py X.Y.Z SOURCE_SHA256`, then
   submit the two Arch manifest changes through a focused PR.
7. Download the tagged source archive and verify it matches the published source
   checksum. Build with `makepkg` and confirm that the package contains no
   build-directory references. Then publish through
   `packaging/arch/publish-to-aur.sh`.

### CI infrastructure failures

Before changing code, inspect failed logs and distinguish project failures from
runner setup failures. A check that fails before checkout with errors such as
`Failed to resolve action download info: Service Unavailable` is a GitHub
infrastructure failure. Retry the workflow when GitHub permits it. Some
generated analysis checks cannot be rerun. In that case, push the next valid
follow-up commit or close and reopen the PR to request a fresh check. Never
merge by dismissing a required infrastructure-failed check.

Check GitHub's official service status before repeatedly retrying zero-step
failures. During a declared Actions outage, pause retries until the service
recovers. Webhook triggers may remain throttled briefly afterward. Once Actions
is operational, rerun failed jobs and use the next valid commit or one
close/reopen cycle for non-rerunnable generated checks.

### Branch protection after CI migrations

When workflow or job names change, verify the required status-check contexts on
`main` before the release PR. GitHub matches those contexts by exact name, so a
stale requirement can block an otherwise passing PR. Replace obsolete contexts
with the current job names; do not bypass branch protection with an
administrator merge.

## Design

- `src/cli.rs` owns native subcommand and flag contracts.
- `src/config.rs` owns TOML configuration and one-time legacy import.
- `src/alpm.rs` owns pacman log and installed-package adapters.
- `src/lists.rs` owns source-specific threat-list parsing.
- `src/ioc.rs` owns runtime, persistence, and cache IOC adapters.
- `src/engine.rs` owns scans, audit, recovery, and exit policy.
- `src/report.rs` owns stable JSON/report output.
- `src/support/` owns what third-party crates used to provide: regular
  expressions, JSON, TOML, SHA-256, gzip, directory walks, local time, and child
  processes. The program has no runtime dependencies. `tests-rust/support.rs`
  compares each module with the crate it replaced, which stays a development
  dependency. Unsupported regular expression syntax is an error.

Keep external commands behind narrow adapters and use environment-injected
fixtures in tests. Tests must not depend on elapsed time, thread scheduling, or
the host: CLI tests start from a cleared environment, `AUR_TEST_NOW` fixes the
clock, and `tests/fixtures/bin` stands in for commands that list processes. Count
work or inspect state instead of racing a deadline. Destructive recovery behavior requires an explicit apply or
force flag. Add dry-run coverage for every destructive recovery path.

## Adding a campaign

Add the campaign metadata and window to `src/model.rs`, list/config fields to
`src/config.rs`, parsing rules to `src/lists.rs` where needed, engine routing,
JSON counters/findings, CLI tests, native integration fixtures, and source
attribution under `data/docs/`.

## Commits

Use Conventional Commits, for example:

```text
feat(scan): add campaign package classifier
fix(recovery): preserve dry-run history
test(cli): cover invalid campaign
```

## Devcontainer

See [the devcontainer guide](.devcontainer/README.md) for the repository toolchain,
setup, checks and platform limits.

## Woodpecker CI

[The delivery contract](docs/woodpecker-publishing.md) describes native Linux
checks, direct GitHub source identity, retained platform exceptions and the
phased publication cutover. `.woodpecker.yml` also validates reconciled Gitea
copies without publication credentials. Existing Actions remain active until
native exact-head checks and host requirements have migrated. Follow the owning
release playbook; no test creates a public tag, release or AUR push.
