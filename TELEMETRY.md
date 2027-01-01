# Optional usage statistics

**Work in progress. This build saves your choice locally. It does not collect or send usage events or generate an installation identifier.** GitCraft has applied for the [OpenPanel open-source program](https://openpanel.dev/open-source). Approval, hosting, retention terms and a public dashboard are pending.

GitCraft is free and open source. Participating installations would help us decide which features to maintain, which operations feel slow and which workflows need reliability improvements.

## Your choice

On the first normal launch, including after upgrading from an older installation, the sharing box starts checked. Nothing is agreed until you save. Uncheck it and save or choose Don’t share to decline. Ask next time, Escape and closing the window leave the choice pending. You can keep using GitCraft either way.

Open **Preferences → Privacy** to change your choice, inspect the field list and read this guide offline. This page describes everything eligible to leave the app. There is no history of individual events stored on disk. With an approved provider, switching off stops the local worker, drops unsent data, forgets the ID and cancels outstanding work where possible. An in-flight request may already have reached the service. Switching off cannot erase prior submissions. A failed save is reported. Check the directory permissions and use the environment override if you cannot persist a refusal.

Administrators can set `GITCRAFT_TELEMETRY_DISABLED=1` **before starting GitCraft**, in the launch environment of every instance. Restart any running instances. The override suppresses the prompt and the worker, locks the control and leaves the saved choice intact. Removing it restores the saved choice. This setting applies only to telemetry. User-requested Git, hosting and other network operations remain independent.

## Identity and local storage

The app keeps `telemetry.json` beside `settings.json`, outside profiles, ordinary settings imports, exports and cloud sync. Do not copy it between computers. It holds disclosure revision 1, the choice, an optional installation ID and the last participating app version. Missing or unreadable data means no permission. New disclosures invalidate earlier opt-ins. Explicit refusals stay in effect. An enabled preview choice without an ID cannot start collection. A configured build asks again before it creates an ID or starts its sender. A change to the hosting or data policy requires review and a new disclosure revision before activation.

With collection configured and confirmed, the OS random source generates 128 bits encoded as 32 hexadecimal characters. The ID is pseudonymous. It links visits across sessions and supports retention estimates. It has no relationship to Git accounts, device attributes, IP addresses, Git configuration, usernames or hardware IDs. Reset installation ID in Privacy to start over when collection is available. Resetting or re-enabling after a refusal gives a fresh ID and session. It cannot unlink previously delivered records. Resetting, copying or reinstalling can affect installation estimates.

## Event schema 1

Each OpenPanel track envelope has a fixed type, an event name, the random ID as `profileId` and these properties.

- `schema` is 1. `version` is the numeric GitCraft release version without build metadata.
- `os` and `arch` are target families such as windows and x86_64. `channel` is stable, preview or test.
- `__geo` is false. GitCraft sends no IP override.
- Optional `duration` is one of `under_100ms`, `100ms_to_1s`, `1s_to_10s`, `10s_to_1m`, `1m_to_1h` or `over_1h` (one hour or longer). For measured jobs this is worker time, excluding queue delays. Prefetched opens measure remaining wait. For session end it measures participating time.

### Complete event catalog

Events indicate adoption or an outcome at most once per session. A missing event does not mean the operation never happened.

- Lifecycle — `app_first_launch`, `app_launched`, `app_session_started`, `app_session_ended`, `app_updated`, `app_shutdown`. First launch means first participating launch. A changed version on startup with an existing opt-in counts as an update. Re-enabling mid-session does not reconstruct updates missed while off. Closing events are best effort. A detached worker can drain for up to half a second if the process stays alive.
- Repository and workspace — `repository_opened`, `repository_open_failed`, `repository_cloned`, `repository_clone_failed`, `repository_initialized`, `repository_init_failed`, `workspace_created`, `workspace_opened`, `sample_repository_opened`. Opening includes restored tabs. Background refreshes are excluded.
- Git results — `commit_created`, `branch_created`, `branch_deleted`, `branch_checked_out`, `remote_fetched`, `remote_pulled`, `remote_pushed`, `merge_completed`, `rebase_completed`, `cherry_pick_completed`, `stash_created`, `stash_applied`, `tag_created`, `worktree_created`, `worktree_removed`, `undo_completed`, `redo_completed`. These describe selected interactive operations. Automatic fetch and post-commit push do not generate these results.
- Failures — `git_operation_failed`, `fetch_failed`, `pull_failed`, `push_failed`. No error text or diagnostic code comes from the repository.
- Features — `diff_viewed`, `file_history_opened`, `terminal_opened`, `pull_request_opened`, `issue_opened`, `blame_opened`, `conflict_editor_opened`, `interactive_rebase_started`, `merge_started`, `rebase_started`. Opening a feature does not guarantee completion.
- AI operations — `ai_completed`, `ai_failed`. No model, service address or content.
- Hosting categories — `provider_github`, `provider_gitlab`, `provider_bitbucket`, `provider_azure`, `provider_gitea`, `provider_forgejo`, `provider_codeberg`. These indicate hosting integration use and cannot tell which site or account a person used.

The event enum and private serializer accept no arbitrary property map. Payloads exclude source, diffs, file data, paths, repository names or URLs, remote hosts, organizations, branches, tags, hashes, commit text, author names, emails, tokens, SSH material, passwords, cookies, environment values, computer names, device identifiers, AI inputs and results, terminal data, clipboard, screenshots, keystrokes, recordings, precise location, stack traces, logs and crash dumps. No continuous resource monitoring or session replay is enabled.

## Delivery and volume

Only a participating primary window can start a session. A nonblocking file lock prevents simultaneous standalone sessions. Other windows reload decisions during normal UI updates. A standalone primary can take over after the previous sender exits without counting another launch. The sender verifies the saved decision and identity before each attempt. A ticket ties measured jobs to the session that started them. Activity while off is never backfilled.

The worker uses GitCraft's Tokio runtime and a separate reqwest client with system proxy support, no redirects, a two-second connection timeout and a five-second request timeout. Its queue holds 32 events in memory. It drops excess work and never waits for delivery on exit. Relay batches contain up to eight events or two seconds of arrivals. Direct OpenPanel requests carry one event each. Timeouts, connection failures and server errors get at most three attempts with two and four seconds of backoff. Rate limits, authentication failures and exhausted retries stop delivery for the session. A lost response can cause duplicate delivery. There is no offline spool or heartbeat.

The limit is 24 distinct events per session, including two slots reserved for session end and shutdown. At 2.5 million events per month that allows roughly 104,000 fully populated sessions before retries. Batching reduces requests, not billable events. Check the actual allowance before launch. Lower the cap, sample whole sessions or remove lower-value events as adoption grows. Enforce a hard project budget at the relay.

## Hosting and privacy review

The [Rust SDK](https://openpanel.dev/docs/sdks/rust) exposes a client secret for server use. The [HTTP API](https://openpanel.dev/docs/api/track) supports track envelopes. GitCraft reuses its existing HTTP stack to control cancellation, fields and batching without a new SDK or a shipped secret. The [upstream authorization code](https://github.com/openpanel-dev/openpanel/blob/a8ac25a95beb2a8deab1e5c083ab0a081329d8df/packages/core/src/modules/ingest/src/client-auth.ts) checks project origin policy, client settings or a verified secret. A desktop binary cannot keep a secret or prove a browser origin.

Prefer a dedicated HTTPS relay for either OpenPanel Cloud or self-hosting. The relay must validate the exact schema and ID format, reject unknown fields, limit bodies to 16 KiB and eight events, enforce request and project quotas, and suppress abusive traffic. Rebuild each approved envelope, force `__geo: false`, strip forwarding headers and send individual requests to the selected OpenPanel /track endpoint using server-held, ingestion-only credentials. Never accept a destination from a client. No relay is deployed here.

Any receiving service and its proxies see the connection IP and time and may log them. OpenPanel can derive a device ID, perform bot detection and infer location from request metadata. Its documented geo switch skips the normal lookup but existing sessions may supply location. Use a dedicated project, no identifying profile calls, no forwarded client IP or user agent and no access logs containing IPs, headers or bodies. Verify device handling, edge and application logs, retention, deletion, regional processing and operator access with the chosen host. These are launch requirements, not guarantees of an unselected service.

## Public reporting and launch checklist

Plan to publish daily, weekly and monthly active installation estimates, first participations, retention, versions, platforms, feature and provider adoption, performance buckets and failure trends. Count distinct participating IDs, never claim an exact human user count. Publish only precomputed aggregates. Suppress groups below 20 distinct installations and complementary groups that would let someone reconstruct them. Limit filter combinations and time granularity. Never publish individual IDs, histories, event streams, raw payloads or an unrestricted provider dashboard.

1. Confirm program status, hosting, terms and event limits. Resolve the privacy review above and approve a relay or explicitly publishable desktop ingestion client.
2. Set the reviewed build-time provider in `crates/gitcraft-core/src/telemetry/mod.rs`. The endpoint is the complete relay URL with no client ID, or the complete /track URL with a verified public client ID. Never ship server secrets or spoof Origin. Set the build channel. Keep test traffic isolated and unconfigured builds disabled.
3. Approve the actual aggregation and suppression rules, then add the reviewed public HTTPS dashboard URL without credentials or query parameters. Update the disclosure, bump its revision and test migration before enabling delivery.
4. Run `cargo test --locked -p gitcraft-core telemetry` for isolated tests, then validate against a separate staging project. Verify opt-out, captured fields and provider-side metadata before maintainer approval. To roll back, restore the absent provider and disable ingestion at the relay.
