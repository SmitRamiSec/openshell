// SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0

//! The images tests create sandboxes from or build their images on.

/// Overrides [`DEFAULT_BASE_IMAGE`], e.g. with a mirror.
const BASE_IMAGE_ENV: &str = "OPENSHELL_TEST_BASE_IMAGE";
/// OpenShell's built-in default sandbox image. Pulling it needs access to
/// nvcr.io.
const DEFAULT_BASE_IMAGE: &str = "nvcr.io/nvidia/base/ubuntu:24.04";

/// The paths `python3` runs from in [`python_image`] images, as network
/// policy binaries: the system Python, the pullable uv image's Python, and the
/// workload image's uv-installed Python behind its virtualenv. Add a path
/// here for an image that installs Python elsewhere.
pub const PYTHON_BINARIES: &[&str] = &[
    "/usr/bin/python*",
    "/usr/local/bin/python*",
    "/sandbox/.uv/python/*/bin/python*",
];

/// The image named by [`BASE_IMAGE_ENV`], or [`DEFAULT_BASE_IMAGE`].
pub fn base_image() -> String {
    image_from_env(BASE_IMAGE_ENV).unwrap_or_else(|| DEFAULT_BASE_IMAGE.to_owned())
}

/// The Python workload. Overrides must run python3 from [`PYTHON_BINARIES`].
pub fn python_image() -> String {
    workload_image("python")
}

/// Use the latest published image unless the build pins a SHA or the caller overrides it.
pub fn workload_image(name: &str) -> String {
    resolve(name, option_env!("OPENSHELL_WORKLOAD_SHA"), image_from_env)
}

fn resolve(name: &str, sha: Option<&str>, lookup: impl FnOnce(&str) -> Option<String>) -> String {
    let key = name.replace('-', "_").to_ascii_uppercase();
    lookup(&format!("OPENSHELL_TEST_{key}_IMAGE")).unwrap_or_else(|| {
        let tag = sha.unwrap_or("latest");
        format!("ghcr.io/ai-openshell/openshell/e2e-{name}:{tag}")
    })
}

fn image_from_env(var: &str) -> Option<String> {
    std::env::var(var)
        .ok()
        .filter(|image| !image.trim().is_empty())
}

#[test]
fn workload_references() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    for (name, variable) in [
        ("python", "OPENSHELL_TEST_PYTHON_IMAGE"),
        ("mcp-conformance", "OPENSHELL_TEST_MCP_CONFORMANCE_IMAGE"),
    ] {
        assert_eq!(
            resolve(name, None, |_| None),
            format!("ghcr.io/ai-openshell/openshell/e2e-{name}:latest")
        );
        assert_eq!(
            resolve(name, Some(sha), |_| None),
            format!("ghcr.io/ai-openshell/openshell/e2e-{name}:{sha}")
        );
        assert_eq!(
            resolve(name, Some(sha), |key| {
                assert_eq!(key, variable);
                Some("mirror:local".into())
            }),
            "mirror:local"
        );
    }
}
