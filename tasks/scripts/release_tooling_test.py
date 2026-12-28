# SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
# SPDX-License-Identifier: Apache-2.0

from __future__ import annotations

import importlib.util
import os
import shutil
import subprocess
import sys
from pathlib import Path

import yaml


def _load_release_module():
    path = Path(__file__).resolve().parent / "release.py"
    spec = importlib.util.spec_from_file_location("openshell_release_tooling", path)
    assert spec is not None
    assert spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


release = _load_release_module()


def _release_jobs(name: str) -> dict:
    path = Path(__file__).resolve().parents[2] / ".github/workflows" / name
    return yaml.load(path.read_text(), Loader=yaml.BaseLoader)["jobs"]


def test_release_workload_support_follows_selected_source(tmp_path: Path) -> None:
    build = _release_jobs("release-build.yml")
    steps = build["compute-versions"]["steps"]
    detect = next(step["run"] for step in steps if step.get("id") == "workloads")
    output = tmp_path / "output"
    for supported in ("false", "true"):
        if supported == "true":
            script = tmp_path / "tests/workload/images.sh"
            script.parent.mkdir(parents=True)
            script.touch()
        subprocess.run(
            ["bash", "-ec", detect],
            cwd=tmp_path,
            env={**os.environ, "GITHUB_OUTPUT": str(output)},
            check=True,
        )
        assert output.read_text().splitlines()[-1] == f"supported={supported}"
    assert (
        build["build-conformance"]["if"]
        == "needs.compute-versions.outputs.workloads == 'true'"
    )
    for caller in ("release.yml", "release-prerelease.yml"):
        assert (
            _release_jobs(caller)["publish"]["with"]["workloads"]
            == "${{ fromJSON(needs.build.outputs.workloads) }}"
        )
    publish = _release_jobs("release-publish.yml")
    assert publish["workloads"]["if"] == "inputs.workloads"
    for step in publish["assemble"]["steps"]:
        if "conformance" in step.get("name", ""):
            assert step["if"].startswith("inputs.workloads")
    assert "inputs.workloads && 'success' || 'skipped'" in publish["release"]["if"]


def test_conformance_partial_upload_retries(tmp_path: Path) -> None:
    steps = _release_jobs("release-publish.yml")["assemble"]["steps"]
    package = next(
        step["run"]
        for step in steps
        if step.get("name") == "Package conformance programs"
    )
    if shutil.which("gtar"):
        package = 'tar() { gtar "$@"; }\n' + package
    assets = tmp_path / "release"
    assets.mkdir()
    for arch in ("aarch64", "x86_64"):
        program = (
            tmp_path
            / "programs"
            / f"openshell-conformance-{arch}-unknown-linux-musl"
            / "openshell-conformance"
        )
        program.parent.mkdir(parents=True)
        program.write_text(arch)
        os.utime(program, (100, 100))

    def run() -> int:
        return subprocess.run(
            ["bash", "-c", package], cwd=tmp_path, check=False
        ).returncode

    assert run() == 0
    sums = assets / "openshell-conformance-checksums-sha256.txt"
    original = sums.read_bytes()
    archive = assets / f"{program.parent.name}.tar.gz"
    archive.unlink()
    os.utime(program, (200, 200))
    assert run() == 0
    assert sums.read_bytes() == original
    # Keep the old archive but rebuild its missing checksum from retained bytes.
    sums.unlink()
    program.write_text("different rebuild")
    assert run() == 0
    assert sums.read_bytes() == original
    archive.unlink()
    assert run() != 0
    assert sums.read_bytes() == original


def test_exact_tag_versions_are_stable_release_versions() -> None:
    versions = release._versions_from_parts((0, 0, 37), 0, "152d05940", "v0.0.37")

    assert versions.python == "0.0.37"
    assert versions.cargo == "0.0.37"
    assert versions.docker == "0.0.37"


def test_dev_versions_share_one_build_identity() -> None:
    versions = release._versions_from_parts((0, 0, 37), 108, "152d05940", "v0.0.37")

    assert versions.python == "0.0.38.dev108+g152d05940"
    assert versions.cargo == "0.0.38-dev.108+g152d05940"
    assert versions.docker == "0.0.38-dev.108-g152d05940"


def test_prerelease_versions_share_tag_identity() -> None:
    versions = release._versions_from_prerelease(
        (0, 1, 0), 1, "152d05940", "v0.1.0-pre.1"
    )

    assert versions.python == "0.1.0rc1"
    assert versions.cargo == "0.1.0-pre.1"
    assert versions.npm == "0.1.0-pre.1"
    assert versions.docker == "0.1.0-pre.1"


def test_semver_tag_parser_excludes_vm_tags() -> None:
    assert release._parse_semver_tag("v0.0.37") == (0, 0, 37)
    assert release._parse_semver_tag("0.0.37") == (0, 0, 37)
    assert release._parse_semver_tag("v0.1.0-pre.1") is None
    assert release._parse_semver_tag("vm-runtime") is None
    assert release._parse_semver_tag("vm-dev") is None


def test_prerelease_tag_parser_requires_positive_sequence() -> None:
    assert release._parse_prerelease_tag("v0.1.0-pre.1") == (0, 1, 0, 1)
    assert release._parse_prerelease_tag("0.1.0-pre.12") == (0, 1, 0, 12)
    assert release._parse_prerelease_tag("v0.1.0") is None
    assert release._parse_prerelease_tag("v0.1.0-pre.0") is None
    assert release._parse_prerelease_tag("v0.1.0-rc.1") is None


def test_dev_versions_ignore_exact_prerelease_tag(monkeypatch) -> None:
    def fake_git(args: list[str]) -> str:
        if args == ["rev-parse", "--short=9", "HEAD"]:
            return "152d05940"
        if args == ["tag", "--merged", "HEAD", "--list", "v*.*.*"]:
            return "v0.0.37\nv0.1.0-pre.1"
        if args == ["rev-list", "v0.0.37..HEAD", "--count"]:
            return "108"
        raise AssertionError(f"unexpected git command: {args}")

    monkeypatch.setattr(release, "_git", fake_git)

    versions = release._compute_dev_versions()

    assert versions.python == "0.0.38.dev108+g152d05940"
    assert versions.cargo == "0.0.38-dev.108+g152d05940"
    assert versions.git_tag == "v0.0.37"
