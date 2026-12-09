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
    let result = Command::new("git").current_dir(repo).args(args).output().unwrap();
    assert!(result.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&result.stderr));
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn launch(root: &Path, phase: &str) {
    let state = if phase == "seed" { "old-state" } else { "state" };
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "storage_child", "--nocapture"])
        .env("GITCRAFT_TEST_STORAGE_ROOT", root)
        .env("GITCRAFT_TEST_STORAGE_PHASE", phase)
        .env("HOME", root.join("home"))
        .env_remove("LOCALAPPDATA")
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join(state))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output().unwrap();
    assert!(output.status.success(), "{phase}: {}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn migrated_profile_retains_real_undo_and_is_shared_with_agent_hooks() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("home")).unwrap();
    fs::create_dir(root.join("runtime")).unwrap();
    fs::set_permissions(root.join("runtime"), fs::Permissions::from_mode(0o700)).unwrap();
    launch(root, "seed");

    let legacy = root.join("home/GitCraft");
    fs::create_dir(&legacy).unwrap();
    // Move a real production snapshot into the old location to model an upgrade.
    fs::rename(root.join("old-state/gitcraft/undo"), legacy.join("undo")).unwrap();
    let undo = fs::read_dir(legacy.join("undo")).unwrap().next().unwrap().unwrap().path();
    let original_undo = fs::read(&undo).unwrap();
    let settings = json!({"settings": {"zoom": 1.5}, "drafts": {"/fixture": "keep this draft"}, "future": [1, 2, 3]});
    fs::write(legacy.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();
    fs::write(legacy.join("settings.json.bak"), b"{\"settings\":{}}").unwrap();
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

#[test]
fn storage_child() {
    let Some(root) = std::env::var_os("GITCRAFT_TEST_STORAGE_ROOT") else { return };
    let root = Path::new(&root);
    let repo = root.join("repo");
    let repo_name = repo.to_str().unwrap();
    let phase = std::env::var("GITCRAFT_TEST_STORAGE_PHASE").unwrap();
    match phase.as_str() {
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
