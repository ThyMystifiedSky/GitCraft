#![cfg(target_os = "linux")]

//! Exercise the production paths (including UndoStore, which uses repository-local files in
//! unit tests) across independent launches with an isolated HOME and XDG environment.

use gitcraft_core::{actions::{Action, Engine}, agent_status, paths, settings_file};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn git(repo: &Path, args: &[&str]) -> String {
    let result = Command::new("git").current_dir(repo).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(result.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&result.stderr));
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn launch(root: &Path, phase: &str) {
    let state = if phase == "seed" { "old-state" } else { "state" };
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "storage_child", "--nocapture"])
        .env("GITCRAFT_TEST_STORAGE_ROOT", root)
        .env("GITCRAFT_TEST_STORAGE_PHASE", phase)
        .env("HOME", root.join("home"))
        .env_remove("LOCALAPPDATA")
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join(state))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("TMPDIR", root.join("tmp"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    if phase == "rootless" { command.env_remove("HOME"); }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{phase}: {}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn migrated_profile_retains_real_undo_and_is_shared_with_agent_hooks() {
    let fixture = profile();
    let root = fixture.path();
    launch(root, "seed");

    let legacy = root.join("home/GitCraft");
    fs::create_dir(&legacy).unwrap();
    fs::set_permissions(&legacy, fs::Permissions::from_mode(0o700)).unwrap();
    // Move a real production snapshot into the old location to model an upgrade.
    fs::rename(root.join("old-state/gitcraft/undo"), legacy.join("undo")).unwrap();
    fs::set_permissions(legacy.join("undo"), fs::Permissions::from_mode(0o700)).unwrap();
    let undo = fs::read_dir(legacy.join("undo")).unwrap().next().unwrap().unwrap().path();
    let original_undo = fs::read(&undo).unwrap();
    let settings = json!({"settings": {"zoom": 1.5}, "drafts": {"/fixture": "keep this draft"}, "future": [1, 2, 3]});
    fs::write(legacy.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();
    fs::write(legacy.join("settings.json.bak"), b"{\"settings\":{}}").unwrap();
    for file in ["settings.json", "settings.json.bak"] {
        fs::set_permissions(legacy.join(file), fs::Permissions::from_mode(0o600)).unwrap();
    }
    let original_settings = fs::read(legacy.join("settings.json")).unwrap();

    launch(root, "migrate");
    launch(root, "hook");
    launch(root, "reopen");
    assert_eq!(fs::read(legacy.join("settings.json")).unwrap(), original_settings);
    assert_eq!(fs::read(&undo).unwrap(), original_undo);
    assert!(root.join("runtime/gitcraft/agent-status/xdg-regression.json").is_file());
    assert!(!legacy.join("agent-status").exists());
    assert!(!legacy.join("sample-project").exists());
}

fn profile() -> tempfile::TempDir {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("home")).unwrap();
    fs::create_dir(root.join("tmp")).unwrap();
    fs::create_dir(root.join("runtime")).unwrap();
    fs::set_permissions(root.join("runtime"), fs::Permissions::from_mode(0o700)).unwrap();
    fixture
}

#[test]
fn migration_without_home_never_imports_shared_temporary_settings() {
    let fixture = profile();
    let legacy = fixture.path().join("tmp/GitCraft");
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("settings.json"), b"{\"settings\":{\"theme\":\"unexpected\"}}").unwrap();
    launch(fixture.path(), "rootless");
    assert!(!fixture.path().join("config/gitcraft/settings.json").exists());
    assert!(legacy.join("settings.json").is_file());
}

#[test]
fn xdg_undo_does_not_prune_legacy_or_other_profiles_pins() {
    let fixture = profile();
    let root = fixture.path();
    launch(root, "seed");
    let repo = root.join("repo");
    let seed_pin = git(&repo, &["for-each-ref", "--format=%(refname)", "refs/gitcraft/undo/"]);
    let seed_prefix = seed_pin.rsplit_once('/').unwrap().0;
    let snapshot = fs::read_dir(root.join("old-state/gitcraft/undo")).unwrap().next().unwrap().unwrap().file_name();
    let key = snapshot.to_str().unwrap().strip_prefix("gitcraft-undo-").unwrap().strip_suffix(".json").unwrap();
    let legacy_oid = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "Legacy-only recovery target"]);
    let profile_oid = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "Other profile's recovery target"]);
    let legacy_pin = format!("refs/gitcraft/undo/{key}/{legacy_oid}");
    let profile_pin = format!("{seed_prefix}/{profile_oid}");
    git(&repo, &["update-ref", &legacy_pin, &legacy_oid]);
    git(&repo, &["update-ref", &profile_pin, &profile_oid]);
    launch(root, "other-profile");
    assert_eq!(git(&repo, &["rev-parse", &legacy_pin]), legacy_oid);
    assert_eq!(git(&repo, &["rev-parse", &profile_pin]), profile_oid);
    git(&repo, &["gc", "--prune=now"]);
    assert_eq!(git(&repo, &["cat-file", "-t", &legacy_oid]), "commit");
    assert_eq!(git(&repo, &["cat-file", "-t", &profile_oid]), "commit");
}

#[test]
fn explicit_legacy_pin_retirement_preserves_active_and_supported_owners() {
    let fixture = profile();
    let root = fixture.path();
    launch(root, "seed");
    let repo = root.join("repo");
    let active = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "Active Undo target"]);
    let obsolete = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "Retired legacy target"]);
    let supported = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "Supported legacy target"]);
    git(&repo, &["-c", "tag.gpgsign=false", "tag", "retirement-target", &active]);
    // A real history save publishes the active profile's pins before legacy retirement.
    launch(root, "retirement-save");
    let snapshot = fs::read_dir(root.join("state/gitcraft/undo")).unwrap().next().unwrap().unwrap().file_name();
    let key = snapshot.to_str().unwrap().strip_prefix("gitcraft-undo-").unwrap().strip_suffix(".json").unwrap();
    let prefix = format!("refs/gitcraft/undo/{key}/");
    for oid in [&active, &obsolete] { git(&repo, &["update-ref", &format!("{prefix}{oid}"), oid]); }
    let other_key = if key == "0000000000000000" { "1111111111111111" } else { "0000000000000000" };
    let supported_pin = format!("refs/gitcraft/undo/{other_key}/{supported}");
    git(&repo, &["update-ref", &supported_pin, &supported]);
    let inventory = git(&repo, &["for-each-ref", "--format=%(refname) %(objectname)", &prefix]);
    // These are the explicit, expected-object deletes documented in STORAGE.md. Other
    // owners' namespaces are neither selected nor automatically retired by GitCraft.
    for line in inventory.lines() {
        let (reference, expected) = line.split_once(' ').unwrap();
        git(&repo, &["update-ref", "--no-deref", "-d", reference, expected]);
    }
    assert!(git(&repo, &["for-each-ref", "--format=%(refname)", &prefix]).is_empty());
    git(&repo, &["gc", "--prune=now"]);
    assert_eq!(git(&repo, &["cat-file", "-t", &active]), "commit");
    assert_eq!(git(&repo, &["rev-parse", &supported_pin]), supported);
    assert!(!Command::new("git").current_dir(&repo).args(["cat-file", "-e", &obsolete]).output().unwrap().status.success());
    launch(root, "retirement-replay");
    assert_eq!(git(&repo, &["rev-parse", "refs/tags/retirement-target"]), active);
}

#[test]
fn undo_and_redo_refuse_replaced_tags() {
    let fixture = profile();
    launch(fixture.path(), "seed");
    launch(fixture.path(), "tag-replay");
}

#[test]
fn storage_child() {
    let Some(root) = std::env::var_os("GITCRAFT_TEST_STORAGE_ROOT") else { return };
    let root = Path::new(&root);
    let repo = root.join("repo");
    let repo_name = repo.to_str().unwrap();
    let phase = std::env::var("GITCRAFT_TEST_STORAGE_PHASE").unwrap();
    match phase.as_str() {
        "retirement-save" => {
            let result = Engine::default().perform(repo_name, Action::DeleteTag { name: "retirement-target".into() });
            assert!(result.ok, "{}", result.message);
        }
        "retirement-replay" => {
            let result = Engine::default().perform(repo_name, Action::Undo);
            assert!(result.ok, "{}", result.message);
        }
        "rootless" => {
            paths::migrate().unwrap();
            assert!(!paths::config_dir().join("settings.json").exists());
        }
        "other-profile" => {
            let engine = Engine::default();
            let result = engine.perform(repo_name, Action::CreateBranch { name: "other-profile".into(), at: None, checkout: false });
            assert!(result.ok, "{}", result.message);
            assert!(engine.perform(repo_name, Action::Undo).ok);
        }
        "tag-replay" => {
            let engine = Engine::default();
            let result = engine.perform(repo_name, Action::CreateTag { name: "release".into(), at: None, message: Some("Original annotation".into()) });
            assert!(result.ok, "{}", result.message);
            let original = git(&repo, &["rev-parse", "refs/tags/release"]);
            git(&repo, &["commit", "--allow-empty", "-qm", "New tip"]);
            let replacement = git(&repo, &["rev-parse", "HEAD"]);
            git(&repo, &["tag", "-f", "release", &replacement]);
            assert!(!engine.perform(repo_name, Action::Undo).ok, "Undo must not delete a replacement tag");
            assert_eq!(git(&repo, &["rev-parse", "refs/tags/release"]), replacement);
            assert!(engine.undo_info(repo_name).undo.is_some());
            git(&repo, &["update-ref", "refs/tags/release", &original]);
            assert!(engine.perform(repo_name, Action::Undo).ok);
            assert!(engine.perform(repo_name, Action::Redo).ok);
            assert_eq!(git(&repo, &["rev-parse", "refs/tags/release"]), original);
            assert!(engine.perform(repo_name, Action::DeleteTag { name: "release".into() }).ok);
            assert!(engine.perform(repo_name, Action::Undo).ok);
            git(&repo, &["tag", "-f", "release", &replacement]);
            assert!(!engine.perform(repo_name, Action::Redo).ok, "Redo must not delete a replacement tag");
            assert_eq!(git(&repo, &["rev-parse", "refs/tags/release"]), replacement);

            assert!(engine.perform(repo_name, Action::CreateTag { name: "symbolic".into(), at: None, message: None }).ok);
            git(&repo, &["symbolic-ref", "refs/tags/symbolic", "refs/heads/main"]);
            assert!(engine.perform(repo_name, Action::Undo).ok);
            assert_eq!(git(&repo, &["rev-parse", "refs/heads/main"]), replacement);
            assert!(git(&repo, &["tag", "--list", "symbolic"]).is_empty());

            assert!(engine.perform(repo_name, Action::CreateTag { name: "invalid".into(), at: None, message: None }).ok);
            let file = fs::read_dir(paths::state_dir().join("undo")).unwrap().next().unwrap().unwrap().path();
            let mut snapshot: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            snapshot["undo"].as_array_mut().unwrap().last_mut().unwrap()["sha"] = json!("");
            fs::write(file, serde_json::to_vec(&snapshot).unwrap()).unwrap();
            assert!(!Engine::default().perform(repo_name, Action::Undo).ok, "an empty saved OID must not disable compare-and-swap");
            assert_eq!(git(&repo, &["rev-parse", "refs/tags/invalid"]), replacement);
        }
        "seed" => {
            fs::create_dir(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            git(&repo, &["config", "user.name", "Storage Test"]);
            git(&repo, &["config", "user.email", "storage@example.invalid"]);
            git(&repo, &["config", "commit.gpgsign", "false"]);
            git(&repo, &["config", "core.hooksPath", ".git/no-hooks"]);
            git(&repo, &["commit", "--allow-empty", "-qm", "Initial fixture"]);
            let result = Engine::default().perform(repo_name, Action::CreateBranch { name: "preserved-undo".into(), at: None, checkout: false });
            assert!(result.ok, "{}", result.message);
            assert!(paths::state_dir().join("undo").is_dir());
        }
        "migrate" => {
            paths::migrate().unwrap();
            assert_eq!(paths::config_dir(), root.join("config/gitcraft"));
            assert_eq!(paths::state_dir(), root.join("state/gitcraft"));
            let file = paths::config_dir().join("settings.json");
            let loaded = settings_file::load(&file).unwrap();
            assert_eq!(loaded["settings"]["zoom"], 1.5);
            assert_eq!(loaded["drafts"]["/fixture"], "keep this draft");
            let mut changes = settings_file::Changes::default();
            changes.settings.insert("theme".into(), Some(json!("light")));
            settings_file::save_changes(&file, &changes).unwrap();
            let engine = Engine::default();
            assert!(engine.undo_info(repo_name).undo.is_some());
            let result = engine.perform(repo_name, Action::Undo);
            assert!(result.ok, "{}", result.message);
            assert!(git(&repo, &["branch", "--list", "preserved-undo"]).is_empty());
        }
        "hook" => {
            agent_status::handle_event("claude", &json!({"session_id": "xdg-regression", "cwd": repo_name, "hook_event_name": "UserPromptSubmit"}).to_string());
            assert_eq!(agent_status::status_dir().unwrap(), root.join("runtime/gitcraft/agent-status"));
        }
        "reopen" => {
            paths::migrate().unwrap();
            let loaded = settings_file::load(&paths::config_dir().join("settings.json")).unwrap();
            assert_eq!(loaded["settings"]["theme"], "light");
            assert_eq!(loaded["future"], json!([1, 2, 3]));
            let engine = Engine::default();
            assert!(engine.undo_info(repo_name).redo.is_some());
            let result = engine.perform(repo_name, Action::Redo);
            assert!(result.ok, "{}", result.message);
            assert!(!git(&repo, &["branch", "--list", "preserved-undo"]).is_empty());
            assert!(agent_status::read_all().iter().any(|state| state.session == "xdg-regression"));
            let sample = gitcraft_core::sample::ensure_sample().unwrap();
            assert_eq!(sample, root.join("data/gitcraft/sample-project"));
            assert_eq!(fs::metadata(paths::data_dir()).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(git(&sample, &["remote", "get-url", "origin"]), root.join("data/gitcraft/sample-origin.git").to_str().unwrap());
        }
        _ => panic!("unknown fixture phase"),
    }
}
