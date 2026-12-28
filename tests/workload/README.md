<!-- SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved. -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# E2E workload images

Local builds use `ghcr.io/ai-openshell/openshell/e2e-<name>:latest` by default.
The [workload publisher](../../.github/workflows/publish-workloads.yml) updates
`latest` from `main` after checking both Linux amd64 and arm64. For a
specific build, replace `latest` with its full published commit SHA.

Set `OPENSHELL_TEST_PYTHON_IMAGE` or `OPENSHELL_TEST_MCP_CONFORMANCE_IMAGE`
to a complete image reference to override either default. The `main` CI
conformance program pins `OPENSHELL_WORKLOAD_SHA` at compile time. Offline
tmachine installers select preloaded `openshell/e2e-<name>:dev` images.
The MCP suite also
requires its [host runner](../suites/features/mcp-conformance/README.md).

## Add a suite image

1. Add `sample.context = "tests/suites/features/sample/image";` to
   [images.nix](images.nix). Use lowercase letters, digits and hyphens.
   Both Nix and testkit derive `OPENSHELL_TEST_SAMPLE_IMAGE` from the name,
   replacing hyphens with underscores. Set `buildArgs` for Docker build arguments.
   `nix run .#workload-images -- archive` saves `images/openshell-e2e-sample-dev.tar`
   under `artifacts/`. The publisher builds both architectures natively.
2. Use `testkit::workload_image("sample")` in the suite. For offline runs,
   add `images = [ (tmachineLib.workload "sample") ];` to the tmachine environment or feature.
   Docker, Podman and K3s load the selected archives and publish the overrides.
   Include `(tmachineLib.workload "python")` if the suite also needs Python. See the
   [MCP feature](../tmachine/features/mcp-conformance.nix) for extra fixtures.
3. On first publication, a package owner must make the new GHCR package
   public if it starts private. Publication checks both architectures without
   credentials; rerun the failed job after changing visibility.

## Python image

`Dockerfile` builds `openshell/e2e-python:dev`, the image E2E tests create
sandboxes from when they need `python3`, curl, git, openssl, or the `sandbox`
user. Build it with `tasks/scripts/e2e-build-workload.sh` and select it with
`export OPENSHELL_TEST_PYTHON_IMAGE=openshell/e2e-python:dev`.

This is not a GPU workload image. Those live in
[`tests/suites/features/gpu/`](../suites/features/gpu/README.md) and
`mise run e2e:workloads:build` builds them.

The venv has `requests` for the `otlp-relay` feature suite; other probe
scripts use only the Python standard library. Test policies allow `python3`
from `/usr/bin`, the uv interpreter under `/sandbox/.uv/python/`, and the
`/sandbox/.venv` in front of it, so keep those paths when changing the image.
