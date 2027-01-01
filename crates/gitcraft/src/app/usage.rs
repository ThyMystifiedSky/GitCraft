//! Translate desktop outcomes to fixed event kinds here. Never serialize an action,
//! result, remote or message. They can all contain sensitive user data.

use super::{App, Msg};
use gitcraft_core::actions::{Action, DesktopActionResult};
use gitcraft_core::hosting::{Provider, RemoteRepo};
use gitcraft_core::telemetry::Event;
use std::time::Instant;

impl App {
    /// Capture consent before dispatch (before enqueue for serialized Git actions).
    /// The normal job path stays unchanged when collection is inactive. The UI
    /// checks the ticket again when applying results, including after a reset.
    pub(super) fn spawn_measured(&self, ticket: Option<u64>, job: impl FnOnce() -> Msg + Send + 'static) {
        if ticket.is_none() {
            return self.spawn(job);
        }
        self.spawn(move || {
            let started = Instant::now();
            let msg = job();
            let elapsed = started.elapsed();
            let Some(event) = outcome(&msg) else { return msg };
            Msg::Apply(Box::new(move |app| {
                app.telemetry.finish(ticket, event, Some(elapsed));
                app.handle(msg);
            }))
        });
    }

    pub(super) fn record_start(&self, ticket: Option<u64>, action: &Action) {
        let event = match action {
            Action::Merge { .. } | Action::MergeSquash { .. } => Event::MergeStarted,
            Action::Rebase { .. } => Event::RebaseStarted,
            Action::InteractiveRebase { .. } => Event::InteractiveRebaseStarted,
            _ => return,
        };
        self.telemetry.finish(ticket, event, None);
    }
}

fn outcome(msg: &Msg) -> Option<Event> {
    Some(match msg {
        Msg::Repo { result, .. } => {
            if result.is_ok() {
                Event::RepositoryOpened
            } else {
                Event::RepositoryOpenFailed
            }
        }
        Msg::Cloned { result, .. } => {
            if result.is_ok() {
                Event::RepositoryCloned
            } else {
                Event::RepositoryCloneFailed
            }
        }
        Msg::Initialized(_, result) => {
            if result.is_ok() {
                Event::RepositoryInitialized
            } else {
                Event::RepositoryInitFailed
            }
        }
        Msg::Ai { result, .. } => {
            if result.is_ok() {
                Event::AiCompleted
            } else {
                Event::AiFailed
            }
        }
        Msg::Acted { action, result, quiet: false, .. } => return action_outcome(action, result),
        _ => return None,
    })
}

fn action_outcome(action: &Action, result: &DesktopActionResult) -> Option<Event> {
    use DesktopActionResult::*;
    let ok = match result {
        Performed(result) | PullIntegrated(result) | Rebased { result, .. } => result.ok,
        WorktreeRemoved(_) => true, // Subsequent branch removal can fail independently.
        PushRejected { .. } | UpstreamMissing { .. } | StashConflicts { .. } => false,
        PullReview { .. } | CheckoutReview { .. } | OpenWorktree { .. } => return None,
    };
    let event = match action {
        Action::Commit { .. } => Event::CommitCreated,
        Action::CreateBranch { .. } => Event::BranchCreated,
        Action::DeleteBranch { .. }
        | Action::DeleteRemoteBranch { .. }
        | Action::DeleteBranchAndRemote { .. }
        | Action::DeleteBranches { .. }
        | Action::DeleteMergedLocal { .. } => Event::BranchDeleted,
        Action::Checkout { branch: true, .. } | Action::CheckoutRemote { .. } => Event::BranchCheckedOut,
        Action::Fetch | Action::FetchRemote { .. } | Action::FetchHistory { .. } => Event::RemoteFetched,
        Action::Pull { mode, .. } if mode == "fetch" => Event::RemoteFetched,
        Action::Pull { .. } | Action::PullBranch { .. } | Action::StashAndPull { .. } => Event::RemotePulled,
        Action::Push { .. }
        | Action::PushBranch { .. }
        | Action::ForcePushBranch { .. }
        | Action::CreateMissingUpstream { .. }
        | Action::PushTag { .. } => Event::RemotePushed,
        Action::Merge { .. } | Action::MergeSquash { .. } => Event::MergeCompleted,
        Action::Rebase { .. } | Action::InteractiveRebase { .. } => Event::RebaseCompleted,
        Action::ContinueRebase | Action::SkipRebase if matches!(result, Rebased { .. }) => Event::RebaseCompleted,
        Action::CherryPick { .. } | Action::CherryPickMany { .. } | Action::InteractiveCherryPick { .. } => {
            Event::CherryPickCompleted
        }
        Action::Stash { .. }
        | Action::StashTracked { .. }
        | Action::StashKeepIndex { .. }
        | Action::StashUntracked { .. }
        | Action::StashHunk { .. }
        | Action::StashFiles { .. } => Event::StashCreated,
        Action::StashPop { .. } | Action::StashApply { .. } => Event::StashApplied,
        Action::CreateTag { .. } => Event::TagCreated,
        Action::WorktreeAdd { .. } => Event::WorktreeCreated,
        Action::WorktreeRemove { .. } | Action::WorktreeRemoveAndBranch { .. } => Event::WorktreeRemoved,
        Action::Undo => Event::UndoCompleted,
        Action::Redo => Event::RedoCompleted,
        _ => return None,
    };
    Some(if ok {
        event
    } else {
        match event {
            Event::RemoteFetched => Event::FetchFailed,
            Event::RemotePulled => Event::PullFailed,
            Event::RemotePushed => Event::PushFailed,
            _ => Event::GitOperationFailed,
        }
    })
}

pub(super) fn provider(remote: &RemoteRepo) -> Event {
    match remote.provider {
        Provider::Github => Event::ProviderGithub,
        Provider::Gitlab => Event::ProviderGitlab,
        Provider::Bitbucket => Event::ProviderBitbucket,
        Provider::Azure => Event::ProviderAzure,
        Provider::Gitea if remote.service == "forgejo" => Event::ProviderForgejo,
        Provider::Gitea if remote.service == "codeberg" => Event::ProviderCodeberg,
        Provider::Gitea => Event::ProviderGitea,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitcraft_core::actions::ActionResult;

    #[test]
    fn headless_revoked_ticket_still_completes_the_job_on_the_same_inbox_turn() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = App::new(&cc, super::super::StartOptions::default(), crate::settings::Store::in_memory());
        app.busy = Some("fixture".into());
        // A stale ticket forces the measured job path but cannot emit an event.
        app.spawn_measured(Some(42), || Msg::Cloned {
            token: 77,
            dir: "private destination".into(),
            result: Err("private diagnostics".into()),
        });
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            for msg in app.inbox.take() {
                let measured = matches!(msg, Msg::Apply(_));
                app.handle(msg);
                if app.busy.is_none() {
                    assert!(measured);
                    return;
                }
            }
            assert!(Instant::now() < deadline, "measured completion failed to clear the pending clone");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn desktop_actions_on_a_private_repository_map_only_to_fixed_event_names() {
        use gitcraft_core::actions::Engine;
        use gitcraft_core::git;
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path().join("sensitive-repository");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.to_str().unwrap();
        let run = |args: &[&str]| assert!(git::run(&dir, args).ok);
        run(&["init", "-q", "-b", "sensitive-main"]);
        run(&["config", "core.hooksPath", "unused-hooks"]);
        run(&["config", "commit.gpgSign", "false"]);
        run(&["config", "user.name", "sensitive-author"]);
        run(&["config", "user.email", "sensitive@example.invalid"]);
        run(&["remote", "add", "origin", "https://github.com/sensitive-org/sensitive-repo.git"]);
        std::fs::write(dir.join("sensitive-file"), "sensitive-text").unwrap();
        run(&["add", "sensitive-file"]);
        let engine = Engine::default();
        let perform = |action: Action| {
            let result = engine.perform_for_desktop(path, action.clone());
            let msg = Msg::Acted {
                tab: 1,
                path: path.into(),
                action: Box::new(action),
                quiet: false,
                dialog_token: None,
                result,
            };
            outcome(&msg).unwrap()
        };
        let commit = perform(Action::Commit {
            summary: "sensitive-summary".into(),
            description: "sensitive-description".into(),
            amend: false,
            stage_all: false,
            skip_hooks: false,
            strip_comments: false,
            sign_off: false,
        });
        let branch = perform(Action::CreateBranch { name: "sensitive-branch".into(), at: None, checkout: true });
        let remote = gitcraft_core::session::remote_of(path, "").unwrap();
        assert_eq!(
            serde_json::to_value([commit, branch, provider(&remote)]).unwrap(),
            serde_json::json!(["commit_created", "branch_created", "provider_github"])
        );
    }

    #[test]
    fn only_explicit_user_operations_and_coarse_results_are_reported() {
        let result = |ok| DesktopActionResult::Performed(ActionResult { ok, message: "secret output".into() });
        let action =
            Action::CreateBranch { name: "private branch".into(), at: Some("private ref".into()), checkout: true };
        assert!(matches!(action_outcome(&action, &result(true)), Some(Event::BranchCreated)));
        assert!(matches!(action_outcome(&action, &result(false)), Some(Event::GitOperationFailed)));
        assert!(matches!(action_outcome(&Action::Fetch, &result(false)), Some(Event::FetchFailed)));
        assert!(action_outcome(&Action::StageAll, &result(true)).is_none());
        assert!(action_outcome(&Action::AutoFetch { prune: true }, &result(true)).is_none());
        let msg = Msg::Acted {
            tab: 1,
            path: "private path".into(),
            action: Box::new(action),
            quiet: true,
            dialog_token: None,
            result: result(true),
        };
        assert!(outcome(&msg).is_none());
    }
}
