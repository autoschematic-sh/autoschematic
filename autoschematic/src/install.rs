use std::process::Stdio;

use anyhow::bail;
use autoschematic_core::{config::Spec, util::load_autoschematic_config};

pub async fn install() -> anyhow::Result<()> {
    let config = load_autoschematic_config()?;

    for prefix in config.prefixes.values() {
        for connector in &prefix.connectors {
            match &connector.spec {
                Spec::Cargo {
                    name,
                    version,
                    git,
                    features,
                    ..
                } => {
                    println!("Installing {name} via Cargo");

                    let mut command = tokio::process::Command::new("cargo");

                    command.args(["install"]);

                    if let Some(git) = git {
                        command.args(["--git", git]);
                    } else if let Some(version) = version {
                        command.args([format!("{name}@{version}")]);
                    } else {
                        command.args([name]);
                    }

                    if let Some(features) = features
                        && !features.is_empty()
                    {
                        command.args(["--features", &features.join(",")]);
                    }

                    let status = command
                        .stdin(Stdio::inherit())
                        .stdout(Stdio::inherit())
                        .stderr(Stdio::inherit())
                        .kill_on_drop(true)
                        .spawn()?
                        .wait()
                        .await?;

                    if !status.success() {
                        bail!("Pre-command failed: {:?}: {}", command, status)
                    }
                }
                Spec::Pip { name, version, .. } => {
                    println!("Installing {name} via Pip");

                    let mut command = tokio::process::Command::new("pip");

                    command.args(["install"]);

                    if let Some(version) = version {
                        command.args([format!("{name}~={version}")]);
                    } else {
                        command.args([name]);
                    }

                    let status = command
                        .stdin(Stdio::inherit())
                        .stdout(Stdio::inherit())
                        .stderr(Stdio::inherit())
                        .kill_on_drop(true)
                        .spawn()?
                        .wait()
                        .await?;

                    if !status.success() {
                        bail!("Pre-command failed: {:?}: {}", command, status)
                    }
                }
                _ => continue,
            }
        }
    }
    Ok(())
}
