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

- Existing destination files take precedence. An existing settings backup also takes precedence when the primary file is missing.
- The primary settings file and its backup are copied together as a recoverable import. The usual settings loader handles a damaged primary and restores a readable backup.
- `egui-window.json`, the earlier native window file, is recognized as well as `window.json`. The existing import from the old web-view release remains available.
- Copies are published atomically without replacing destination files. Migration locks coordinate simultaneous launches. Separate completion records in the config and state directories prevent later launches from importing stale files again.
- An interrupted import is retried. A failed import stops startup and reports the error on stderr instead of proceeding with an incomplete profile.
- Original files are retained. Existing sample repositories also stay in place: saved repository paths, working changes, local remotes, and undo identities remain valid. Opening a new bundled sample uses the XDG data directory.

Close older GitCraft versions before upgrading. Original and migrated files are not synchronized afterward. To return to an older release, its original files are still present; any newer preference changes must be transferred separately while both versions are closed. The migration does not delete `~/GitCraft` automatically.

For an isolated profile, set `HOME`, all three persistent XDG variables, and a private `XDG_RUNTIME_DIR` before starting the built executable with `--new-window`. Give agent hooks the same environment. Merely overriding `HOME` does not isolate an inherited absolute XDG path.

## Windows and macOS

These platforms retain their existing layout: `LOCALAPPDATA/GitCraft` when `LOCALAPPDATA` is set, otherwise `HOME/GitCraft` (with the existing temporary-directory fallback). Linux's XDG migration is not run on these platforms.
