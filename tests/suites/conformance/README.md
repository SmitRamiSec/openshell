# Conformance suites

Conformance checks the public contract every compute driver must meet.
Browse [the modules](src/) or use `list` below for current tests and descriptions.

## Running it

Start with a registered test gateway that uses your compute driver. Tests
create and delete sandboxes. With the [prerequisites](#prerequisites) in
place, run from a writable directory on the test host. The CLI's active
gateway is the [default](#select-a-gateway). Use `export` to select another.

```shell
export OPENSHELL_GATEWAY=my-gateway
openshell-conformance ready
openshell-conformance list
openshell-conformance run --junit results.xml
```

### Prerequisites

- Use a test gateway with plaintext or mTLS authentication. See
  [gateway registration](https://docs.nvidia.com/openshell/latest/how-it-works/gateways/overview#register-an-existing-gateway)
  and [authentication](https://docs.nvidia.com/openshell/latest/how-it-works/gateways/authentication).
- On the Unix test host, put `openshell` and `openshell-conformance` from the
  gateway's OpenShell release tag or commit on `PATH`. Install `git`, `ssh`
  and `ssh-keygen`.
- Sandboxes must reach temporary HTTP servers on the test host at
  `host.openshell.internal`. A remote Kubernetes cluster generally cannot do
  this ([#5409](https://github.com/ai-openshell/openshell/issues/5409)).
- The driver must be able to start the default sandbox image and the
  [Python workload image](../../workload/README.md). Published programs
  select the matching GHCR image by release tag or full development SHA.
  For a mirror or offline use, set `OPENSHELL_TEST_PYTHON_IMAGE` on the
  test host to the mirrored or preloaded image reference.

#### Download and verify the Linux binaries

On Linux x86_64 or aarch64, use the GitHub CLI to download both archives
from [Releases](https://github.com/ai-openshell/openshell/releases).
Run in a fresh directory with Bash. Enter the gateway's release tag or
`dev` for the latest development build:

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

#### Optional: build from source

If you need to build the binaries, follow the [build prerequisites](../../../CONTRIBUTING.md)
and run these commands in Bash:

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

Local builds default to `openshell/e2e-python:dev`. Set the image override
above or build the image from the checkout with a local container engine:

```shell
tasks/scripts/e2e-build-workload.sh
```

If the driver uses a separate image store, load `openshell/e2e-python:dev` there.

### Select a gateway

Use `openshell gateway list` to find the name to substitute for `my-gateway`.
`OPENSHELL_GATEWAY_ENDPOINT` takes precedence over `OPENSHELL_GATEWAY`, so
unset it when selecting by name. If both are unset, the CLI's active gateway
is the default. Set `OPENSHELL_WORKSPACE` to test a workspace other than `default`.

### Understand the results

If `ready` fails, check the endpoint, credentials and CLI
before running tests. Direct `run` exits 0 on success, 1 for test failures
and 2 for usage or execution errors. Inspect `results.xml` for failed and
skipped tests. Check image pulls and host connectivity before attributing
a failure to the driver. Rerun by name substring:

```shell
openshell-conformance run cli_create_exec_list_delete
```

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

To keep a JUnit report, set an absolute path in your nextest profile.
Relative paths in the default store disappear with the temporary workspace.
For example, from a writable results directory:

```shell
cat > conformance-nextest.toml <<EOF
[profile.default.junit]
path = "$PWD/results.xml"
EOF
openshell-conformance nextest --config-file "$PWD/conformance-nextest.toml" --test-threads 4
```

For older programs with `nextest-metadata` but no shortcut, use the same
config file and keep the binary in place while running nextest:

```shell
metadata=$(mktemp -d "$PWD/conformance.XXXXXXXX")
openshell-conformance nextest-metadata "$metadata"
cargo-nextest nextest run --cargo-metadata "$metadata/cargo-metadata.json" \
  --binaries-metadata "$metadata/binaries-metadata.json" \
  --config-file "$PWD/conformance-nextest.toml"
```

Remove the metadata directory when finished. From a source checkout, Cargo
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
