//! `model check FILE [--picture PNG] [--size WxH]`: what the engine will do with one model
//! file, as the command `model.check` answers it (`docs/control-protocol.md`).

use crate::args::Args;
use crate::commands::{absolute, exec, folder, host, print, print_json};
use crate::{CliError, Res, help};
use serde_json::json;

/// `model <action> ...`.
pub fn model(raw: &[String]) -> Res {
    let Some((action, rest)) = raw.split_first() else {
        return print(help::MODEL);
    };
    match action.as_str() {
        "--help" | "-h" => print(help::MODEL),
        "check" => check(rest),
        other => Err(CliError::Usage(format!(
            "unknown action `{other}`; the action is: check"
        ))),
    }
}

/// `model check FILE [--picture PNG] [--size WxH]`: the file's folder is the read root; the
/// answer is the command's JSON. With `--picture` the model is drawn too and the PNG written to
/// the file given (its folder is the write root).
fn check(raw: &[String]) -> Res {
    let a = Args::parse(raw, &["--picture", "--size"], &[])?;
    if a.help() {
        return print(help::MODEL);
    }
    let file = absolute(a.required_file("the model FILE to check")?)?;
    let picture = a.value("--picture")?.map(absolute).transpose()?;
    let mut params = json!({"path": file.display().to_string()});
    if let (Some(target), Some(map)) = (&picture, params.as_object_mut()) {
        map.insert("picture".into(), json!(true));
        map.insert("picture_path".into(), json!(target.display().to_string()));
        if let Some(text) = a.value("--size")? {
            let (width, height) = crate::commands::size_of(text)?;
            map.insert("width".into(), json!(width));
            map.insert("height".into(), json!(height));
        }
    }
    let mut host = host(Some(folder(&file)), picture.as_deref().map(folder));
    print_json(&exec(&mut host, "model.check", &params)?)
}
