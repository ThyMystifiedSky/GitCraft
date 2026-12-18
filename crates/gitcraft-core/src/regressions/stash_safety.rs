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

fn perform(engine: &Engine, dir: &Path, action: Action) {
    let result = engine.perform(dir.to_str().unwrap(), action);
    assert!(result.ok, "{}", result.message);
}

fn restore_backup(dir: &Path) -> Action {
    Action::RestoreDiscard { reference: crate::discard_backups::list(dir).unwrap().remove(0).reference }
}

#[test]
fn discard_backup_preflights_untracked_collisions_before_applying_anything() {
    let folder = fixture("discard-overlap");
    let dir = folder.path();
    let engine = Engine::default();
    fs::write(dir.join("file.txt"), "tracked edit").unwrap();
    fs::write(dir.join("new"), "stashed").unwrap();
    perform(&engine, dir, Action::DiscardAll);
    fs::write(dir.join("new"), "collision").unwrap();
    for action in [Action::Undo, restore_backup(dir)] {
        let result = engine.perform(dir.to_str().unwrap(), action);
        assert!(!result.ok && result.message.contains("new"), "{}", result.message);
        assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "base\n");
        assert_eq!(fs::read_to_string(dir.join("new")).unwrap(), "collision");
    }
    fs::remove_file(dir.join("new")).unwrap();
    perform(&engine, dir, Action::Undo);
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "tracked edit");
}

#[test]
fn discard_backup_restores_staged_deletion_with_a_same_name_replacement() {
    let folder = fixture("discard-replace");
    let dir = folder.path();
    let engine = Engine::default();
    run(dir, &["rm", "--cached", "file.txt"]);
    fs::write(dir.join("file.txt"), "replacement").unwrap();
    fs::write(dir.join("extra"), "untracked").unwrap();
    let before = run(dir, &["status", "--porcelain"]);
    perform(&engine, dir, Action::DiscardAll);
    perform(&engine, dir, Action::Undo);
    assert_eq!(run(dir, &["status", "--porcelain"]), before);
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "replacement");
    assert!(engine.undo_info(dir.to_str().unwrap()).redo.is_some());
    perform(&engine, dir, Action::Redo);
    assert!(run(dir, &["status", "--porcelain"]).is_empty());
    perform(&engine, dir, restore_backup(dir));
    assert_eq!(run(dir, &["status", "--porcelain"]), before);
}

#[test]
fn discard_backup_recovers_edited_rename_after_historical_restore() {
    let folder = fixture("discard-rename");
    let dir = folder.path();
    let engine = Engine::default();
    let sha = head(dir);
    run(dir, &["mv", "file.txt", "old"]);
    run(dir, &["commit", "-m", "rename"]);
    run(dir, &["mv", "old", "file.txt"]);
    fs::write(dir.join("file.txt"), "working edit").unwrap();
    perform(&engine, dir, Action::RestoreFiles { sha, paths: vec!["file.txt".into()] });
    perform(&engine, dir, restore_backup(dir));
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "working edit");
    assert_eq!(run(dir, &["status", "--short"]), "RM old -> file.txt");
}

#[test]
fn discard_review_accepts_a_staged_deletion_with_a_missing_parent() {
    let folder = fixture("discard-deleted");
    let dir = folder.path();
    fs::create_dir(dir.join("dir")).unwrap();
    run(dir, &["mv", "file.txt", "dir/file.txt"]);
    run(dir, &["commit", "-m", "in directory"]);
    run(dir, &["rm", "dir/file.txt"]);
    assert!(!dir.join("dir").exists());
    let snapshot = crate::actions::discard_snapshot(dir, None).unwrap();
    perform(&Engine::default(), dir, Action::DiscardReviewed {
        head: head(dir), branch: "refs/heads/main".into(), status: git::status(dir), snapshot,
    });
    assert!(dir.join("dir/file.txt").exists());
}

#[test]
fn discard_all_stops_before_partial_cleanup_of_changed_submodule() {
    let folder = fixture("discard-submodule");
    let dir = folder.path();
    let child = fixture("discard-child");
    run(child.path(), &["commit", "--allow-empty", "-m", "second"]);
    run(dir, &["-c", "protocol.file.allow=always", "submodule", "add", child.path().to_str().unwrap(), "lib"]);
    run(dir, &["commit", "-m", "include lib"]);
    run(&dir.join("lib"), &["switch", "--detach", "HEAD~1"]);
    fs::write(dir.join("file.txt"), "edit").unwrap();
    let result = Engine::default().perform(dir.to_str().unwrap(), Action::DiscardAll);
    assert!(!result.ok && result.message.contains("lib"), "{}", result.message);
    assert_eq!(fs::read_to_string(dir.join("file.txt")).unwrap(), "edit");
    assert!(run(dir, &["stash", "list"]).is_empty());
}

#[test]
fn stash_branch_allows_clean_tracked_file_removed_by_checkout() {
    let folder = fixture("stash-branch");
    let dir = folder.path();
    fs::write(dir.join("new"), "untracked").unwrap();
    run(dir, &["stash", "push", "-u"]);
    run(dir, &["switch", "-c", "other"]);
    fs::write(dir.join("new"), "tracked").unwrap();
    run(dir, &["add", "new"]);
    run(dir, &["commit", "-m", "other"]);
    perform(&Engine::default(), dir, Action::StashBranch { index: 0, expected: None, name: "recover".into() });
    assert_eq!(fs::read_to_string(dir.join("new")).unwrap(), "untracked");
    assert_eq!(run(dir, &["status", "--short"]), "?? new");
    assert_eq!(run(dir, &["show", "other:new"]), "tracked");
}
