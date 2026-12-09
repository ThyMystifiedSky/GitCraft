# Preferences and application files

## Linux

GitCraft follows the [XDG Base Directory Specification](https://specifications.freedesktop.org/basedir-spec/latest/):

| Files | Environment variable | Default directory |
| --- | --- | --- |
| `settings.json`, its backup and lock | `XDG_CONFIG_HOME` | `~/.config/gitcraft` |
| `window.json`, `undo/`, `diagnostics.log`, `diagnostics.previous.log` | `XDG_STATE_HOME` | `~/.local/state/gitcraft` |
| New `sample-project`, `sample-origin.git`, and `sample-conflict` repositories | `XDG_DATA_HOME` | `~/.local/share/gitcraft` |
| Live `agent-status/` events and permission replies | `XDG_RUNTIME_DIR` | `$XDG_RUNTIME_DIR/gitcraft` |

The `gitcraft` subdirectory is appended to each base directory. Empty or relative XDG values are ignored. `settings.json` retains its existing format, including profiles, open tabs, commit drafts, and fields saved by other versions.

The runtime directory must belong to the current user and have mode `0700`. When `XDG_RUNTIME_DIR` is unavailable or unsuitable, GitCraft reports the fallback on stderr and uses `gitcraft-runtime-<effective-uid>` under the system temporary directory. The GUI and separately launched agent hooks use the same location when given the same environment. An existing fallback directory with unsuitable ownership, permissions, or type is refused. Old agent states expire after six hours; runtime events are never imported from an earlier installation.

### Upgrading from `~/GitCraft`

On the first normal launch, GitCraft copies its existing preferences and persistent state into the appropriate XDG directories. If `LOCALAPPDATA` was set for an earlier Linux build, that build's `LOCALAPPDATA/GitCraft` directory is the source instead.

Automatic import requires an explicit absolute `LOCALAPPDATA` or `HOME`. An absent, empty, or relative source root does not select the working directory or the old shared temporary `GitCraft` folder. Source directories and opened files must belong to the current user and must not be writable by group or other users. An unsuitable source stops migration with an error identifying it; originals remain intact. For recovery from an ambiguous old location, close GitCraft, inspect the files, and copy the wanted preferences and state into the appropriate XDG destinations manually.

- Existing destination files take precedence. An existing settings backup also takes precedence when the primary file is missing.
- The primary settings file and its backup are copied together as a recoverable import. The usual settings loader handles a damaged primary and restores a readable backup.
- `egui-window.json`, the earlier native window file, is recognized as well as `window.json`. The existing import from the old web-view release remains available.
- Copies are published atomically without replacing destination files. Migration locks coordinate simultaneous launches. A shared read lock waits for an existing legacy preference writer while allowing other readers, including on network filesystems that require write access for an exclusive lock. Separate completion records in the config and state directories prevent later launches from importing stale files again.
- An interrupted import is retried only from its recorded source. Each in-progress selection records the canonical source directory and its filesystem identity. A changed, replaced, missing, or unset source stops recovery before another profile can supply the missing files. Settings and persistent state each have their own selection record. A failed import stops startup and reports the error on stderr instead of proceeding with an incomplete profile.
- Original files are retained. Existing sample repositories also stay in place: saved repository paths, working changes, local remotes, and undo identities remain valid. Opening a new bundled sample uses the XDG data directory.

Close older GitCraft versions before upgrading. Original and migrated files are not synchronized afterward. Newer preference changes must be transferred separately while both versions are closed. The migration does not delete `~/GitCraft` automatically.

To resume a failed import, restore the original source and environment first. If that source is no longer available, or an older development build left an unverified selection record, keep the application closed, archive the affected incomplete destination directory, and recover into a fresh destination from one verified profile. Keep the archive for comparison rather than combining a primary and backup from different profiles.

### Undo and switching versions

Each Linux XDG state directory has its own Git object-retention refs, separate from the legacy Undo refs. Saving one profile's history cannot release another profile's object pins. In the new build, Undo and Redo also check the recorded tag object atomically before deleting a tag; a replacement tag is retained.

Preserved pre-upgrade Undo files are an archive, not a validated rollback history: the repository can change after they were copied. An older executable does not gain the new replay checks. Before downgrading, close both versions and archive both active Undo directories (`~/GitCraft/undo` and `$XDG_STATE_HOME/gitcraft/undo`, defaulting to `~/.local/state/gitcraft/undo`) outside their active locations. Start the chosen version with empty Undo/Redo histories. Do the same before returning to the newer version after using the older one. Keep the archives for inspection; do not restore a stale snapshot as live Undo history. Use `LOCALAPPDATA/GitCraft/undo` instead of `~/GitCraft/undo` if that was the earlier Linux build's location.

#### Permanently retiring legacy object pins

Archiving an Undo JSON file does not remove its Git refs. Legacy refs deliberately retain recovery objects while an older owner or its archived history is still needed. After permanently retiring a particular pre-XDG history, its pins can be retired explicitly, per repository:

1. Ensure every still-active XDG profile/worktree has successfully saved its imported Undo/Redo history through normal use. A save publishes its required object pins before retiring any of its own obsolete pins. Merely opening a repository does not do this. If any active history has not been saved and verified, keep the legacy pins.
2. Close all GitCraft versions and other Git writers. Make a repository backup that includes the complete Git directory and the internal refs, and keep the corresponding history metadata.
3. Inspect the refs and their full object IDs:

   ```sh
   git for-each-ref --format='%(refname) %(objectname)' refs/gitcraft/undo/
   ```

   Legacy pins have the form `refs/gitcraft/undo/<repository-key>/<object-id>`; XDG pins include an additional `xdg-<storage-key>` component. Verify that the objects still needed by each active imported history have its XDG pins. Select only legacy refs belonging to the permanently retired history. Retain refs belonging to any supported legacy owner or archive whose recovery objects are still wanted.
4. For each selected legacy ref, set `legacy_ref` and `expected_oid` to the exact full values from the inventory, then remove only that ref:

   ```sh
   : "${legacy_ref:?Set the full legacy ref from the inventory}" "${expected_oid:?Set its full object ID}"
   git update-ref --no-deref -d "$legacy_ref" "$expected_oid"
   ```

   Stop on an error and recheck the inventory; the expected object ID prevents deleting a ref changed since inspection. Do not delete the parent namespace or any XDG/other owner's refs. Objects that are no longer reachable become eligible for Git's normal garbage collection; objects retained by active XDG or supported legacy owners remain available. This explicit retirement is not part of automatic startup migration.

### Agent hooks after a side-by-side upgrade

An in-place executable update keeps installed hook commands pointing at the updated program. A separate old executable continues writing to its old location. Open the desired GitCraft build and use **Preferences > External Tools > Live Status Hooks > Set up** for Claude Code and Codex after a side-by-side upgrade or downgrade. The new build checks the executable in its installed hook commands, so a stale command is shown as **Not set up** and can be rebound without removing unrelated hooks or settings. Claude commands sharing an entry retain their sibling commands and metadata. Codex setup/removal owns only the top-level GitCraft `notify` value; profile notifications, comments, and other settings are preserved, and invalid TOML is left untouched. The GUI and hook processes must still receive the same runtime environment.

For an isolated profile, set `HOME`, all three persistent XDG variables, and a private `XDG_RUNTIME_DIR` before starting the built executable with `--new-window`. Give agent hooks the same environment. Merely overriding `HOME` does not isolate an inherited absolute XDG path.

## Windows and macOS

These platforms retain their existing layout: `LOCALAPPDATA/GitCraft` when `LOCALAPPDATA` is set, otherwise `HOME/GitCraft` (with the existing temporary-directory fallback). Linux's XDG migration is not run on these platforms.
