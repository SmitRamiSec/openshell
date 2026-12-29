// SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::EnvironmentDisk;

#[derive(Clone, Deserialize)]
pub struct Config {
    pub environments: Vec<Environment>,
    pub installers: Vec<Installer>,
    pub testsuites: Vec<Testsuite>,
}

#[derive(Clone, Deserialize)]
pub struct Environment {
    /// Also names the flake attribute `tmachine-envs.<name>` that builds
    /// the environment's boot files (see [`crate::EnvironmentDisk`]).
    pub name: String,
    /// Environment and ordered features, also written to the boot directory.
    #[serde(default)]
    pub selection: Option<String>,
    /// Optional install-time Ansible hook for environment fixtures built from
    /// the commit under test (e.g., `middleware-http-hooks`).
    #[serde(default)]
    pub install: Option<Playbooks>,
}

#[derive(Clone, Deserialize)]
pub struct Playbooks {
    pub playbooks: Vec<PathBuf>,
    #[serde(default)]
    pub inputs: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
}

#[derive(Clone, Deserialize)]
pub struct Installer {
    pub name: String,
    /// Only installers adding features have a per-environment selection.
    #[serde(rename = "byEnvironment", default)]
    pub by_environment: Option<BTreeMap<String, Option<Environment>>>,
    #[serde(flatten)]
    pub hook: Playbooks,
}

#[derive(Clone, Deserialize)]
pub struct Testsuite {
    pub name: String,
    #[serde(flatten)]
    pub hook: Playbooks,
    #[serde(default)]
    pub interactive: bool,
}

fn lookup<'a, T>(
    items: &'a [T],
    kind: &str,
    name: &str,
    key: impl Fn(&T) -> &str,
) -> Result<&'a T> {
    items
        .iter()
        .find(|item| key(item) == name)
        .with_context(|| {
            let choices = items.iter().map(key).collect::<Vec<_>>().join(", ");
            format!("tmachine {kind} {name:?} is not defined; choose one of: {choices}")
        })
}

impl Config {
    /// Resolve the boot files and their matching install hook together.
    pub async fn resolve<'a>(
        &'a self,
        name: &str,
        installer: Option<&'a Installer>,
        dir: Option<&Path>,
    ) -> Result<(&'a Environment, EnvironmentDisk)> {
        let mut environment = self.environment(name)?;
        if let Some(installer) = installer
            && let Some(variants) = &installer.by_environment
        {
            let installer = &installer.name;
            environment = variants
                .get(name)
                .and_then(Option::as_ref)
                .with_context(|| {
                    format!(
                        "installer {installer} features cannot be applied to {name}; \
                     build the {name}.byInstaller.{installer} attribute for details"
                    )
                })?;
        }
        let disk = EnvironmentDisk::resolve(&environment.name, dir).await?;
        if let Some(expected) = &environment.selection {
            let actual = std::fs::read_to_string(disk.path().join("selection"))
                .with_context(|| format!("missing feature selection for {}", environment.name))?;
            ensure!(
                actual == *expected,
                "boot files for {actual} do not match requested {expected}"
            );
        }
        Ok((environment, disk))
    }

    pub fn environment(&self, name: &str) -> Result<&Environment> {
        lookup(&self.environments, "environment", name, |env| &env.name)
    }

    pub fn installer(&self, name: &str) -> Result<&Installer> {
        lookup(&self.installers, "installer", name, |installer| {
            &installer.name
        })
    }

    pub fn testsuite(&self, name: &str) -> Result<&Testsuite> {
        lookup(&self.testsuites, "testsuite", name, |suite| &suite.name)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let yaml = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read configuration from {}", path.display()))?;
        serde_saphyr::from_str(&yaml)
            .with_context(|| format!("failed to parse configuration from {}", path.display()))
    }
}
