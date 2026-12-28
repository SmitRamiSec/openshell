# Workloads suite

The `workloads` crate runs real tools doing realistic tasks in sandboxes, such
as building a C project with `make`. Conformance checks the contract every
driver must meet; a workload here checks that a tool users run actually works,
and may only work on some drivers. The crate also builds the
`openshell-workloads` program, which runs the same tests.

| Workload | Test | Covers |
|---|---|---|
| `make` | `make_builds_a_c_program` | `make` builds a C program, it runs, and `make -q` finds nothing to rebuild. Skipped in CI until [#4102](https://github.com/ai-openshell/openshell/issues/4102) is fixed (see [`unsupported.yaml`](../unsupported.yaml)) |

Each workload has its own image, built from `<workload>/` on a base pinned by
digest, with the `sandbox` user (uid and gid 1000) that the testkit base policy
runs as. The images are listed in
[`tests/workload/images.nix`](../../workload/README.md) as `e2e-<workload>` and
published to `ghcr.io/ai-openshell/openshell/e2e-<workload>`. A test uses the
published image unless `OPENSHELL_TEST_<WORKLOAD>_IMAGE` names another. The
tmachine `ubuntu-k3s-workloads` environment loads the images built from the
checkout and sets those variables, so its tests need no network.

## Running it

In a tmachine VM, as CI does with the `test:e2e` label:

```shell
nix run .#openshell-test-runner -- run \
  --environment ubuntu-k3s-workloads --installer k3s \
  --family workloads
```

Against a local gateway, with the published image:

```shell
cargo nextest run --locked \
  --manifest-path tests/suites/workloads/Cargo.toml --test-threads 1
```

## Adding a workload

1. Add `<workload>/Dockerfile` and the files it copies.
2. Add `e2e-<workload>` to `tests/workload/images.nix` and to `images` in
   `tests/tmachine/features/workloads.nix`.
3. Add `src/<workload>.rs` with a `#[testkit::test]` that reads
   `OPENSHELL_TEST_<WORKLOAD>_IMAGE`, a `mod` line in `src/lib.rs`, and a row
   in the table above.
