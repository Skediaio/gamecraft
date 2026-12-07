//! `cargo xtask release-check` on a temporary git repository: the tag against the manifest of
//! its commit, annotated tags only, and a release on the main ref.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::PathBuf;
use std::process::Command;

/// The VisionCraft rev of the temporary manifest.
const PIN: &str = "1111111111111111111111111111111111111111";

/// A temporary repository, removed when it is dropped.
struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("xtask-release-check-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let repo = Repo { dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// A new, empty bare repository, as an origin to push to.
    fn bare(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("xtask-release-check-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = Command::new("git")
            .args(["init", "-q", "--bare", "-b", "main"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        dir
    }

    /// Runs git here with an identity of its own, and no global configuration.
    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Release check",
                "-c",
                "user.email=gamecraft@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&self.dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Writes the manifest with `version` and commits it with `message`; gives the short hash.
    fn commit(&self, version: &str, message: &str) -> String {
        let manifest = format!(
            "[workspace.package]\nversion = \"{version}\"\n\n[workspace.dependencies]\n\
             visioncraft-render = {{ git = \"https://github.com/Skediaio/visioncraft\", rev = \"{PIN}\" }}\n\
             visioncraft-flora = {{ git = \"https://github.com/Skediaio/visioncraft\", rev = \"{PIN}\" }}\n\
             visioncraft-core = {{ git = \"https://github.com/Skediaio/visioncraft\", rev = \"{PIN}\" }}\n"
        );
        std::fs::write(self.dir.join("Cargo.toml"), manifest).unwrap();
        self.git(&["add", "Cargo.toml"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "--short=7", "HEAD"])
            .trim()
            .to_owned()
    }

    fn tag(&self, name: &str, annotated: bool) {
        if annotated {
            self.git(&["tag", "-a", "-m", &format!("GameCraft {name}"), name]);
        } else {
            self.git(&["tag", name]);
        }
    }

    /// `cargo xtask release-check` with `args` here: whether it succeeded, its notes and the rest.
    fn check(&self, args: &[&str]) -> (bool, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(args)
            .current_dir(&self.dir)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_tag_that_is_the_manifest_version_prints_its_notes() {
    let repo = Repo::new("notes");
    repo.commit("0.1.0", "feat: a first feature");
    let head = repo.commit("0.1.0", "docs: a note");
    repo.tag("v0.1.0", true);
    let (ok, notes, said) = repo.check(&["release-check", "v0.1.0"]);
    assert!(ok, "{said}");
    assert!(
        notes.starts_with("Changes so far: 2 commits.\n\n### Features\n- a first feature (`"),
        "{notes}"
    );
    assert!(!notes.contains("a note"), "{notes}");
    assert!(notes.contains("Not listed: docs 1."), "{notes}");
    assert!(
        notes.contains(&format!("- VisionCraft at rev `{PIN}`")),
        "{notes}"
    );
    assert!(
        said.contains("annotated") && said.contains(&head) && !said.contains("no tag"),
        "{said}"
    );
    // A pre-release of the manifest's version needs no bump.
    repo.commit("0.1.0", "fix: a fix after the release");
    repo.tag("v0.1.0-rc.1", true);
    let (ok, notes, _) = repo.check(&["release-check", "v0.1.0-rc.1"]);
    assert!(ok);
    assert!(
        notes.starts_with(
            "A pre-release of 0.1.0.\n\nChanges since v0.1.0: 1 commit.\n\n### Fixes\n- a fix after the release (`"
        ),
        "{notes}"
    );
}

#[test]
fn a_tag_that_is_not_the_manifest_version_fails_naming_both() {
    let repo = Repo::new("mismatch");
    repo.commit("0.1.0", "feat: a feature");
    repo.tag("v0.2.0", true);
    let (ok, notes, said) = repo.check(&["release-check", "v0.2.0"]);
    assert!(!ok);
    assert!(notes.is_empty(), "{notes}");
    assert!(
        said.contains("tag `v0.2.0` is version 0.2.0")
            && said.contains("Cargo.toml is 0.1.0")
            && said.contains("`v0.1.0`"),
        "{said}"
    );
    let (ok, notes, said) = repo.check(&["release-check", "1.0"]);
    assert!(!ok && notes.is_empty());
    assert!(said.contains("does not start with `v`"), "{said}");
}

#[test]
fn a_lightweight_tag_is_refused() {
    let repo = Repo::new("lightweight");
    repo.commit("0.1.0", "feat: a feature");
    repo.tag("v0.1.0", false);
    let (ok, notes, said) = repo.check(&["release-check", "v0.1.0"]);
    assert!(!ok);
    assert!(notes.is_empty(), "{notes}");
    assert!(
        said.contains("lightweight") && said.contains("git tag -a"),
        "{said}"
    );
}

#[test]
fn a_tag_that_is_not_there_yet_is_checked_against_head() {
    let repo = Repo::new("missing");
    repo.commit("0.1.0", "feat: a feature");
    let (ok, notes, said) = repo.check(&["release-check", "v0.1.0-rc.1"]);
    assert!(ok, "{said}");
    assert!(
        said.contains("no tag `v0.1.0-rc.1`") && said.contains("HEAD"),
        "{said}"
    );
    assert!(notes.contains("### Features\n- a feature (`"), "{notes}");
    // The manifest is the commit's: a bump that is not committed is not seen.
    std::fs::write(
        repo.dir.join("Cargo.toml"),
        "[workspace.package]\nversion = \"9.9.9\"\n",
    )
    .unwrap();
    let (ok, notes, said) = repo.check(&["release-check", "v9.9.9"]);
    assert!(!ok && notes.is_empty());
    assert!(said.contains("Cargo.toml is 0.1.0"), "{said}");
}

#[test]
fn a_release_is_on_the_main_ref_and_a_pre_release_may_be_anywhere() {
    let repo = Repo::new("main-ref");
    let origin = Repo::bare("main-ref-origin");
    repo.git(&["remote", "add", "origin", origin.to_str().unwrap()]);
    repo.commit("0.1.0", "feat: on main");
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["switch", "-q", "-c", "side"]);
    repo.commit("0.2.0", "feat: on the side");

    // A pre-release may be on any branch.
    repo.tag("v0.2.0-rc.1", true);
    let (ok, notes, said) = repo.check(&[
        "release-check",
        "v0.2.0-rc.1",
        "--main-ref",
        "refs/remotes/origin/main",
    ]);
    assert!(ok, "{said}");
    assert!(notes.contains("- on the side (`"), "{notes}");

    // A release is on main.
    repo.tag("v0.2.0", true);
    let main = ["--main-ref", "refs/remotes/origin/main"];
    let (ok, notes, said) = repo.check(&["release-check", "v0.2.0", main[0], main[1]]);
    assert!(!ok && notes.is_empty());
    assert!(said.contains("not on `refs/remotes/origin/main`"), "{said}");
    // Without the ref, where the commit is not asked.
    let (ok, _, said) = repo.check(&["release-check", "v0.2.0"]);
    assert!(ok, "{said}");
    // The ref is given in full, and it is here.
    let (ok, _, said) = repo.check(&["release-check", "v0.2.0", "--main-ref", "origin/main"]);
    assert!(!ok && said.contains("not a full ref"), "{said}");
    let (ok, _, said) = repo.check(&[
        "release-check",
        "v0.2.0",
        "--main-ref",
        "refs/remotes/origin/nope",
    ]);
    assert!(
        !ok && said.contains("is not a ref of this repository"),
        "{said}"
    );
    // Once the side is on main, the release is on it.
    repo.git(&["push", "-q", "origin", "side:main"]);
    let (ok, _, said) = repo.check(&["release-check", "v0.2.0", main[0], main[1]]);
    assert!(ok, "{said}");
}
