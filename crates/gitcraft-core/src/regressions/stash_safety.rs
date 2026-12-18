use super::{fixture, head};
use crate::actions::{Action, Engine};
use crate::git;
use std::{fs, path::Path};

fn run(dir: &Path, args: &[&str]) -> String {
    let out = git::run(dir, args);
    assert!(out.ok, "{args:?} {}", out.message());
    out.stdout.trim_end().to_owned()
}

fn clone(dir: &Path) -> tempfile::TempDir {
    let local = tempfile::tempdir().unwrap();
    let url = url::Url::from_file_path(dir).unwrap();
    run(local.path(), &["clone", "-c", "core.autocrlf=false", url.as_str(), "."]);
    run(local.path(), &["config", "user.name", "Test"]);
    run(local.path(), &["config", "user.email", "test@example.com"]);
    local
}

fn index_only(dir: &Path) {
    fs::write(dir.join("file.txt"), "only in index\n").unwrap();
    run(dir, &["add", "file.txt"]);
    fs::write(dir.join("file.txt"), "base\n").unwrap();
}

#[test]
fn pull_preserves_index_only_content_for_automatic_and_confirmed_stashes() {
    for automatic in [true, false] {
        let remote = fixture("pull-staged");
        let local = clone(remote.path());
        let dir = local.path();
        run(remote.path(), &["commit", "--allow-empty", "-m", "incoming"]);
        index_only(dir);
        let action = if automatic {
            Action::Pull { mode: "rebase".into(), autostash: Some(true) }
        } else {
            Action::StashAndPull { mode: "rebase".into(), initialize_submodules: false, review: None }
        };
        let result = Engine::default().perform(dir.to_str().unwrap(), action);
        assert!(result.ok, "{}", result.message);
        assert_eq!(head(dir), head(remote.path()));
        assert_eq!(run(dir, &["show", ":file.txt"]), "only in index");
        assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "base\n");
    }
}

#[test]
fn pop_keeps_index_only_content_on_index_refusal() {
    let folder = fixture("pop-staged");
    let dir = folder.path();
    index_only(dir);
    run(dir, &["stash", "push"]);
    fs::write(dir.join("file.txt"), "other\n").unwrap();
    run(dir, &["commit", "-am", "other"]);
    let result = Engine::default().perform(dir.to_str().unwrap(), Action::StashPop {
        index: 0, expected: None, without_index: false,
    });
    assert!(result.message.contains("stash"), "{}", result.message);
    assert_eq!(run(dir, &["show", "stash@{0}^2:file.txt"]), "only in index");
    assert_eq!(run(dir, &["show", ":file.txt"]), "other");
}

#[test]
fn stash_cleanup_preserves_an_ignored_directory_replacing_a_file() {
    let folder = fixture("ignored-dir");
    let dir = folder.path();
    fs::write(dir.join(".git/info/exclude"), "file.txt/\n").unwrap();
    fs::remove_file(dir.join("file.txt")).unwrap();
    fs::create_dir(dir.join("file.txt")).unwrap();
    fs::write(dir.join("file.txt/private"), "local").unwrap();
    for action in [
        Action::Stash { message: String::new() },
        Action::StashTracked { message: String::new() },
        Action::StashKeepIndex { message: String::new() },
        Action::DiscardAll,
    ] {
        let result = Engine::default().perform(dir.to_str().unwrap(), action);
        assert!(!result.ok && result.message.contains("file.txt"), "{}", result.message);
        assert_eq!(fs::read_to_string(dir.join("file.txt/private")).unwrap(), "local");
        assert!(run(dir, &["stash", "list"]).is_empty());
    }
}

#[test]
fn ordinary_pull_protects_ignored_files_in_every_mode() {
    let remote = fixture("pull-ignored");
    let local = clone(remote.path());
    let dir = local.path();
    fs::write(dir.join(".git/info/exclude"), "private\n").unwrap();
    fs::write(dir.join("private"), "local").unwrap();
    fs::write(remote.path().join("private"), "remote").unwrap();
    run(remote.path(), &["add", "private"]);
    run(remote.path(), &["commit", "-m", "incoming"]);
    let original = head(dir);
    for mode in ["ff", "ffonly", "rebase"] {
        let action = Action::Pull { mode: mode.into(), autostash: None };
        let result = Engine::default().perform(dir.to_str().unwrap(), action);
        assert!(!result.ok && result.message.contains("private"), "{}", result.message);
        assert_eq!(head(dir), original);
        assert_eq!(fs::read_to_string(dir.join("private")).unwrap(), "local");
    }
}

#[test]
fn stash_and_pull_uses_the_literal_local_branch_name() {
    let remote = fixture("pull-literal");
    let local = clone(remote.path());
    let dir = local.path();
    run(remote.path(), &["branch", "other"]);
    run(remote.path(), &["commit", "--allow-empty", "-m", "main change"]);
    let expected = head(remote.path());
    run(remote.path(), &["switch", "other"]);
    run(remote.path(), &["commit", "--allow-empty", "-m", "other change"]);
    run(dir, &["fetch"]);
    run(dir, &["branch", "--track", "topic", "origin/other"]);
    run(dir, &["switch", "-c", "refs/heads/topic"]);
    run(dir, &["config", "branch.refs/heads/topic.remote", "origin"]);
    run(dir, &["config", "branch.refs/heads/topic.merge", "refs/heads/main"]);
    fs::write(dir.join("file.txt"), "local").unwrap();
    let result = Engine::default().perform(dir.to_str().unwrap(), Action::StashAndPull {
        mode: "rebase".into(), initialize_submodules: false, review: None,
    });
    assert!(result.ok, "{}", result.message);
    assert_eq!(head(dir), expected);
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "local");
}

#[test]
fn stash_and_pull_requires_the_checkout_that_blocked_the_pull() {
    use crate::actions::DesktopActionResult;
    let remote = fixture("pull-checkout");
    let local = clone(remote.path());
    let dir = local.path();
    run(dir, &["branch", "--track", "other", "origin/main"]);
    run(remote.path(), &["commit", "--allow-empty", "-m", "incoming"]);
    fs::write(dir.join("file.txt"), "edit").unwrap();
    let engine = Engine::default();
    let path = dir.to_str().unwrap();
    let action = Action::Pull { mode: "rebase".into(), autostash: Some(false) };
    let DesktopActionResult::PullReview { review, .. } = engine.perform_for_desktop(path, action) else {
        panic!("expected pull review");
    };
    run(dir, &["switch", "other"]);
    let original = head(dir);
    let result = engine.perform(path, Action::StashAndPull {
        mode: "rebase".into(), initialize_submodules: false, review: Some(review),
    });
    assert!(!result.ok);
    assert_eq!(head(dir), original);
    assert!(run(dir, &["stash", "list"]).is_empty());
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "edit");
}
