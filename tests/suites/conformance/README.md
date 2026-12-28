# Conformance suites

Conformance checks the public contract every compute driver must meet.
Browse [the modules](src/) or use `list` below for current tests and descriptions.

## Running it

With a registered test gateway and matching binaries on `PATH`, run
directly on a Unix host. If `OPENSHELL_GATEWAY` and
`OPENSHELL_GATEWAY_ENDPOINT` are unset, the suite uses the CLI's active
gateway by default. Skip the `export` line to use it.

```shell
export OPENSHELL_GATEWAY=my-gateway
openshell-conformance ready
openshell-conformance list
openshell-conformance run --junit results.xml
```

### Prepare your test gateway

Use a disposable gateway configured with the compute driver you want to test,
including an external driver. Tests create and delete sandboxes. Ask the
operator for the gateway's OpenShell release tag or commit. Use `openshell`
and `openshell-conformance` built for your test host from that revision.
On Linux x86_64 or aarch64, use the GitHub CLI to download and verify both
archives from [Releases](https://github.com/ai-openshell/openshell/releases).
Run in a fresh directory with Bash and substitute the matching tag, or `dev`
for the latest development build:

```shell
read -rp 'OpenShell release tag: ' tag
target="$(uname -m)-unknown-linux-musl"
gh release download "$tag" --repo ai-openshell/openshell \
  --pattern "openshell-$target.tar.gz" --pattern openshell-checksums-sha256.txt \
  --pattern "openshell-conformance-$target.tar.gz" --pattern openshell-conformance-checksums-sha256.txt &&
  sha256sum --check --ignore-missing openshell{,-conformance}-checksums-sha256.txt &&
  tar -xzf "openshell-$target.tar.gz" &&
  tar -xzf "openshell-conformance-$target.tar.gz" &&
  export PATH="$PWD:$PATH"
```

The driver needs access to the default sandbox image and the
[Python workload](../../workload/README.md). Published programs select the
GHCR image by release tag or full development SHA. For offline use or a
mirror, set `OPENSHELL_TEST_PYTHON_IMAGE` to the preloaded or mirrored
reference on the test host.

Install `git`, `ssh` and `ssh-keygen` on the test host. Configure sandbox DNS
and routing so `host.openshell.internal` reaches temporary HTTP servers on
that host. A remote Kubernetes cluster generally cannot do this
([#5409](https://github.com/ai-openshell/openshell/issues/5409)).

Check `openshell gateway list`. If the gateway is missing, register it with
the endpoint supplied by the operator. For example, for local plaintext:

```shell
openshell gateway add http://127.0.0.1:8080 --name my-gateway
```

For local mTLS, stage the operator's bundle in a private directory such as
`$HOME/my-gateway-tls` with files `ca.crt`, `client/tls.crt` and
`client/tls.key`. Select that bundle explicitly during registration:

```shell
OPENSHELL_LOCAL_TLS_DIR="$HOME/my-gateway-tls" \
  openshell gateway add https://localhost:8080 --local --name my-gateway
```

Browser authentication is unsupported. Unset `OPENSHELL_GATEWAY_ENDPOINT`
because it overrides the named endpoint. Set `OPENSHELL_WORKSPACE` if you
need a workspace other than `default`.

Run the quickstart above from any writable directory, substituting your
gateway name. If `ready` fails, check the endpoint, credentials and CLI
before running tests. Direct `run` exits 0 on success, 1 for test failures
and 2 for usage or execution errors. Inspect `results.xml` for failed and
skipped tests. Check image pulls and host connectivity before attributing
a failure to the driver. Rerun by name substring:

```shell
openshell-conformance run cli_create_exec_list_delete
```

### Local builds

To build from source, start with the [build prerequisites](../../../CONTRIBUTING.md)
and run the following in Bash:

```shell
read -rp 'Gateway release tag or commit: ' revision
git clone https://github.com/ai-openshell/openshell.git
cd openshell
git checkout --detach "$revision"
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked -p openshell-cli --bin openshell
cargo build --locked --manifest-path tests/suites/conformance/Cargo.toml --bin openshell-conformance
export PATH="$CARGO_TARGET_DIR/debug:$PATH"
```

Local builds default to `openshell/e2e-python:dev`. Run
`tasks/scripts/e2e-build-workload.sh` and load the image into the driver's
image store, or set `OPENSHELL_TEST_PYTHON_IMAGE` to an available image.

### Other ways to run

For parallel runs, [install cargo-nextest](https://nexte.st/docs/installation/)
on `PATH`. The shortcut forwards arguments to `cargo-nextest nextest run`,
streams its output and returns its exit status. Use an absolute path for
`OPENSHELL_BIN` if overriding the CLI: nextest runs tests in a temporary workspace.

On Unix, Ctrl-C cancels the foreground job. Ctrl-Z suspends it and `fg`
resumes it. Automation should signal the job's process group to cancel it.
Signaling only the wrapper PID can leave nextest running.

```shell
openshell-conformance nextest --test-threads 4
openshell-conformance nextest -E 'test(cli_create_exec_list_delete)'
```

The shortcut deletes its temporary workspace, including reports in nextest's
default store. To keep JUnit reports or use older programs with
`nextest-metadata` but no shortcut, keep the binary in place and run:

```shell
metadata=$(mktemp -d "$PWD/conformance.XXXXXXXX")
openshell-conformance nextest-metadata "$metadata"
cat > "$metadata/nextest.toml" <<'EOF'
[profile.default.junit]
path = "junit.xml"
EOF
cargo-nextest nextest run --cargo-metadata "$metadata/cargo-metadata.json" \
  --binaries-metadata "$metadata/binaries-metadata.json" \
  --config-file "$metadata/nextest.toml"
```

Copy `$metadata/target/nextest/default/junit.xml` before removing the
metadata directory. From a source checkout, Cargo
can build and run the same suite:

```shell
cargo nextest run --locked --manifest-path tests/suites/conformance/Cargo.toml
```

Without a subcommand the binary accepts libtest arguments. Copy an exact
name from the terse listing:

```shell
openshell-conformance --list --format terse
openshell-conformance cli::cli_create_exec_list_delete --exact --nocapture
```

See [test programs](../../testkit/README.md#test-programs) for filters and exit
codes and [unsupported tests](../../testkit/README.md#unsupported-tests) for CI exceptions.

## Adding a test

Add a `#[testkit::test]` function to an existing module. For a new area, declare
its module in [src/lib.rs](src/lib.rs). Follow the [shared gateway rules](../../../TESTING.md#sharing-a-gateway).

## What a test may assert

- Assert only what the public contract promises: the proto comments and the
  published docs.
- Assert `phase` and `exit_code`. Don't assert condition reasons.
- Check that something did not happen by reading state, not by sleeping.
- Don't test behavior that only some drivers have. A test that can't pass on
  every environment isn't conformance; put it in `tests/suites/features` or `tests/suites/drivers`. The Docker,
  Podman and VM driver suites live in `ai-openshell/desktop`.
- Use the CLI for upload, download, connect and forward. Rely on its exit code
  and `--output json`.
- Add a testkit helper instead of calling raw gRPC from a test.
