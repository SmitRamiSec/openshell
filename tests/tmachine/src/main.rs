// SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES. All rights reserved.
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use tmachine::config::Config;
use tmachine::{install, test};

#[derive(Parser)]
#[command(name = "tmachine")]
struct Cli {
    #[arg(long, default_value = "config.yaml")]
    config: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the environment's directory, from TMACHINE_RESOLVE_ENVIRONMENT.
    Setup {
        environment: String,
        /// Include features required by this installer.
        installer: Option<String>,
    },
    Install {
        /// The environment's boot files: `rootfs.qcow2`, `vmlinuz`, `initrd`,
        /// `root-args`, `layers.tar`, `selection`, `identity` and optional `inputs.ext4`.
        /// Defaults to the directory printed by `setup <environment> <installer>`.
        #[arg(long, value_name = "DIR")]
        environment_dir: Option<PathBuf>,
        environment: String,
        installer: String,
    },
    Test {
        /// As for `install`.
        #[arg(long, value_name = "DIR")]
        environment_dir: Option<PathBuf>,
        environment: String,
        installer: String,
        testsuite: String,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // A SIGTERM from CI cancellation must not leave QEMU holding the SSH port.
    tmachine::until_signal(run(cli))
        .await
        .unwrap_or_else(|status| std::process::exit(status))
}

async fn run(cli: Cli) -> Result<()> {
    let config = Config::load(&cli.config)?;
    match cli.command {
        Command::Setup {
            environment,
            installer,
        } => {
            let installer = installer
                .as_deref()
                .map(|name| config.installer(name))
                .transpose()?;
            let (_, disk) = config.resolve(&environment, installer, None).await?;
            println!("{}", disk.path().display());
        }
        Command::Install {
            environment_dir,
            environment,
            installer,
        } => {
            let installer = config.installer(&installer)?;
            let (environment, env_disk) = config
                .resolve(&environment, Some(installer), environment_dir.as_deref())
                .await?;
            install(&env_disk, environment, installer).await?;
        }
        Command::Test {
            environment_dir,
            environment,
            installer,
            testsuite,
        } => {
            let installer = config.installer(&installer)?;
            let testsuite = config.testsuite(&testsuite)?;
            let (environment, env_disk) = config
                .resolve(&environment, Some(installer), environment_dir.as_deref())
                .await?;
            test(&env_disk, environment, installer, testsuite).await?;
        }
    }

    Ok(())
}
