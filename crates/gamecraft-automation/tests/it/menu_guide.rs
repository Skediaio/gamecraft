//! `docs/menus.md` works as it stands: its files are written as they are on the page, its
//! commands go through the JSON-lines server, and the menu it promises is there.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, host_in};
use gamecraft_automation::rpc;
use serde_json::{Value, json};
use std::fs;

const PAGE: &str = include_str!("../../../../docs/menus.md");

/// The fenced blocks whose opening line starts with `tag`: what follows it on that line, and
/// the block's text.
fn blocks(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(String, String)> = None;
    for line in PAGE.lines() {
        match &mut open {
            None => {
                if let Some(rest) = line.strip_prefix(tag) {
                    open = Some((rest.trim().to_string(), String::new()));
                }
            }
            Some(_) if line == "```" => out.extend(open.take()),
            Some((_, text)) => {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    assert!(open.is_none(), "a block is not closed");
    out
}

#[test]
fn the_settings_menu_of_the_page_is_there_when_its_steps_are_done() {
    let dir = TempDir::new("menu-guide");
    let files = blocks("```json gamecraft-file=");
    assert_eq!(files.len(), 5, "the page has five files");
    for (name, text) in files {
        let path = dir.join(&format!("mygame/{name}"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let commands = blocks("```jsonl gamecraft-example");
    assert_eq!(commands.len(), 1);
    let mut host = host_in(&dir);
    let results: Vec<Value> = commands[0]
        .1
        .lines()
        .map(|line| {
            let reply = rpc::handle_line(&mut host, line).expect("a reply");
            let reply: Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(reply["ok"], true, "{line}\n-> {reply}");
            reply["result"].clone()
        })
        .collect();
    assert_eq!(results[1]["problems"], json!([]), "the check finds nothing");
    let opened = &results[2];
    let tabs: Vec<&str> = opened["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["text"].as_str())
        .collect();
    assert_eq!(tabs, ["Picture", "Sound", "Keys"]);
    let first = &opened["columns"][0][0];
    assert_eq!(
        (&first["name"], &first["text"]),
        (&json!("Text size"), &json!("100 %"))
    );
    assert_eq!(
        results[3]["help"]["text"],
        json!("How large the words are. Press for the next size.")
    );
    assert_ne!(results[4]["columns"][0][0]["text"], json!("100 %"));
    assert_eq!(results[5]["screen"], json!("sound"));
    assert_eq!(results[7]["unread"], json!([]));
    assert_eq!(results[9]["open"], json!(false), "Back from a tab left it");
}
