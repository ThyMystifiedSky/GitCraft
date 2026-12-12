# Changelog entries

Each pull request adds its own entry here, as a file of its own, instead of editing `CHANGELOG.md`. Pull requests then never conflict over the same lines of the changelog.

## Adding an entry

Create `changelog.d/<name>.<category>.md`:

- `<name>` is a short name for the change, such as `double-click-stage`. It only has to be different from the other files here.
- `<category>` is one of `added`, `changed`, `deprecated`, `removed`, `fixed` or `security`, in lower case, as in [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

The file holds the entry, in plain language that says what users or contributors will notice. Leave out the leading `- ` and the link to the pull request: they are added when the release notes are made.

```markdown
Double-click a changed file to stage or unstage it and go straight to the next file.
```

A change that fits two categories gets one file for each. A longer entry can run over several lines. Skip an entry for a change with no notable effect, such as formatting or test-only edits.

## What happens to it

The release workflow reads these files together with `CHANGELOG.md` and groups them into the release notes under **What's Changed**. The link to the pull request comes from the title of the commit that added the file, which GitHub ends with `(#123)` when the pull request is squash merged. If you merge in another way, put the link at the end of the entry yourself, in the format [RELEASING.md](../RELEASING.md#changelog) describes.

When a release is archived into dated sections of `CHANGELOG.md`, its files are deleted from this folder. Entries written straight into `CHANGELOG.md` before this folder existed are still read and archived as they always were.

`node scripts/changelog-release.mjs assemble` prints what the release will read, for a quick check.
