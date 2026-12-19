use std::{fs, path::Path, process::Command};

fn install(root: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_autoschematic"))
        .current_dir(root)
        .env("CARGO_HOME", root.join("empty-cargo-home"))
        .args(["--plain", "install"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn install_needs_no_cargo_registry_for_local_connectors() {
    let dir = tempfile::tempdir().unwrap();
    git2::Repository::init(dir.path()).unwrap();
    fs::write(
        dir.path().join("autoschematic.ron"),
        r#"AutoschematicConfig(prefixes: {"/": Prefix(connectors: [
            Connector(shortname: "local", spec: Binary(path: "./connector")),
        ])})"#,
    )
    .unwrap();
    install(dir.path());
}

#[test]
fn install_reads_the_linked_worktrees_own_config() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = git2::Repository::init(dir.path().join("main"))?;
    let signature = git2::Signature::now("Test", "test@example.com")?;
    let tree = repo.find_tree(repo.index()?.write_tree()?)?;
    repo.commit(Some("HEAD"), &signature, &signature, "Initial commit", &tree, &[])?;
    let checkout = dir.path().join("checkout");
    repo.worktree("linked", &checkout, None)?;
    fs::write(checkout.join("autoschematic.ron"), "AutoschematicConfig(prefixes: {})")?;
    install(&checkout);
    Ok(())
}
