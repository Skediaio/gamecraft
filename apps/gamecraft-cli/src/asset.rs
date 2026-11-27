//! `asset reimport DIR [--path P] [--dry-run]`: a project's models from before the texture
//! store, brought into it from the command line (the command `asset.reimport`).

use crate::args::Args;
use crate::commands::{absolute, exec, folder, host, print, print_json};
use crate::{CliError, Res, help};
use serde_json::json;

/// `asset <action> ...`.
pub fn asset(raw: &[String]) -> Res {
    let Some((action, rest)) = raw.split_first() else {
        return print(help::ASSET);
    };
    match action.as_str() {
        "--help" | "-h" => print(help::ASSET),
        "reimport" => reimport(rest),
        other => Err(CliError::Usage(format!(
            "unknown action `{other}`; the action is: reimport"
        ))),
    }
}

/// `asset reimport DIR [--path P] [--dry-run]`: the project in DIR is opened and
/// `asset.reimport` runs over the root pack's models; the answer is the command's.
fn reimport(raw: &[String]) -> Res {
    let a = Args::parse(raw, &["--path"], &["--dry-run"])?;
    if a.help() {
        return print(help::ASSET);
    }
    let dir = absolute(a.required_file("the project folder DIR")?)?;
    // The folder that holds the project is the read root (its dependencies are found beside
    // it) and the write root (the reimport writes into the project's root pack).
    let parent = folder(&dir);
    let mut host = host(Some(parent.clone()), Some(parent));
    exec(
        &mut host,
        "project.open",
        &json!({"path": dir.display().to_string()}),
    )?;
    let mut params = json!({});
    if let (Some(path), Some(map)) = (a.value("--path")?, params.as_object_mut()) {
        map.insert("path".into(), json!(path));
    }
    if a.has("--dry-run")
        && let Some(map) = params.as_object_mut()
    {
        map.insert("dry_run".into(), json!(true));
    }
    print_json(&exec(&mut host, "asset.reimport", &params)?)
}
