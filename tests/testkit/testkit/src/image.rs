// SPDX-FileCopyrightText: Copyright (c) 2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0

//! The images tests create sandboxes from or build their images on.

/// Overrides [`DEFAULT_BASE_IMAGE`], e.g. with a mirror.
const BASE_IMAGE_ENV: &str = "OPENSHELL_TEST_BASE_IMAGE";
/// OpenShell's built-in default sandbox image. Pulling it needs access to
/// nvcr.io.
const DEFAULT_BASE_IMAGE: &str = "nvcr.io/nvidia/base/ubuntu:24.04";

#[derive(serde::Deserialize)]
struct Workload {
    name: String,
    #[serde(rename = "override")]
    variable: String,
}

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

/// Resolve a name from tests/workload/images.json. Published programs embed
/// their release tag or full commit SHA; local builds use the host-built tag.
pub fn workload_image(name: &str) -> String {
    resolve(name, option_env!("OPENSHELL_WORKLOAD_TAG"), image_from_env)
}

fn resolve(name: &str, tag: Option<&str>, lookup: impl FnOnce(&str) -> Option<String>) -> String {
    let images: Vec<Workload> = serde_json::from_str(include_str!("../../../workload/images.json"))
        .expect("invalid workload manifest");
    let image = images
        .iter()
        .find(|image| image.name == name)
        .unwrap_or_else(|| panic!("unknown workload image: {name}"));
    lookup(&image.variable).unwrap_or_else(|| match tag {
        Some(tag) => format!("ghcr.io/ai-openshell/openshell/e2e-{name}:{tag}"),
        None => format!("openshell/e2e-{name}:dev"),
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
            format!("openshell/e2e-{name}:dev")
        );
        for tag in ["v1.2.3", sha] {
            assert_eq!(
                resolve(name, Some(tag), |_| None),
                format!("ghcr.io/ai-openshell/openshell/e2e-{name}:{tag}")
            );
            assert_eq!(
                resolve(name, Some(tag), |key| {
                    assert_eq!(key, variable);
                    Some("mirror:local".into())
                }),
                "mirror:local"
            );
        }
    }
}
