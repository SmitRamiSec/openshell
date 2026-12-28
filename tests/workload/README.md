<!-- SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved. -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# E2E workload images

With a registered gateway, put the matching `openshell` CLI and Linux
`openshell-conformance` program on `PATH`. The release archive is
`openshell-conformance-<x86_64 or aarch64>-unknown-linux-musl.tar.gz`.

```shell
export OPENSHELL_GATEWAY=my-gateway
openshell-conformance ready
openshell-conformance run --junit results.xml
```

The driver pulls `ghcr.io/ai-openshell/openshell/e2e-python:<tag>` during
sandbox creation. The binary embeds the release tag (including `v`) or the
full commit SHA for a published development build. Both Linux amd64 and arm64
use the same reference. The `test-inputs:<sha>` artifact carries the development
programs and offline archives separately from the pullable images.

Set `OPENSHELL_TEST_PYTHON_IMAGE` or `OPENSHELL_TEST_MCP_CONFORMANCE_IMAGE`
to a complete image reference to use a mirror or preloaded image. Local Cargo
builds default to `openshell/e2e-<name>:dev`. To build against published
images, set `OPENSHELL_WORKLOAD_TAG` to the exact release tag or published
SHA **when compiling**. The MCP suite also requires its [host runner](../suites/features/mcp-conformance/README.md).

## Add a suite image

1. Add an entry to [images.json](images.json), for example
   `{"name":"sample","context":"tests/suites/features/sample/image","override":"OPENSHELL_TEST_SAMPLE_IMAGE"}`.
   Use a unique lowercase name and a repository-relative context containing
   `Dockerfile`. The shared host build saves `images/openshell-e2e-sample-dev.tar`
   under `artifacts/`. The publisher builds both architectures natively.
2. Use `testkit::workload_image("sample")` in the suite. For offline k3s,
   set `k3s.install = tmachineLib.k3sWorkload "sample";` on the environment
   feature. This selects the archive and sets the override. See the
   [MCP feature](../tmachine/features/mcp-conformance.nix) for extra fixtures.
   The normal `k3s` installer imports the selected workloads. It defaults to
   Python when no feature selects a workload. Include the Python workload
   explicitly if a feature needs it alongside another image.
3. On first publication, a package owner must make the new GHCR package
   public if it starts private. Publication checks both architectures without
   credentials; rerun the failed job after changing visibility.

## Python image

`Dockerfile` builds `openshell/e2e-python:dev`, the image E2E tests create
sandboxes from when they need `python3`, curl, git, openssl, or the `sandbox`
user. Build it with `tasks/scripts/e2e-build-workload.sh`. `testkit::python_image()`
selects it for local builds.

This is not a GPU workload image. Those live in
[`tests/suites/features/gpu/`](../suites/features/gpu/README.md) and
`mise run e2e:workloads:build` builds them.

The venv has `requests` for the `otlp-relay` feature suite; other probe
scripts use only the Python standard library. Test policies allow `python3`
from `/usr/bin`, the uv interpreter under `/sandbox/.uv/python/`, and the
`/sandbox/.venv` in front of it, so keep those paths when changing the image.
