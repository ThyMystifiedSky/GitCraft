import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { assembleChangelog, FRAGMENT_DIR, parseFragmentName, readFragmentsAt, recordRelease, releaseNotes, retireFragments } from './changelog-release.mjs';

const base = `# Changelog

## [Unreleased]

### Added

- Direct bullet.

### Fixed

- Direct fix.

## [0.1.5] - 2026-11-11

### Added

- Old.

[Unreleased]: https://github.com/o/r/compare/v0.1.5...HEAD
`;

const fragment = (name, text, pr, time = 0) => ({ name, text, pr, time });

test('fragment names carry a slug and one of the changelog categories', () => {
  assert.deepEqual(parseFragmentName('double-click.added.md'), { slug: 'double-click', category: 'Added' });
  assert.deepEqual(parseFragmentName('a.b.security.md'), { slug: 'a.b', category: 'Security' });
  for (const name of ['README.md', 'notes.md', 'x.feature.md', 'x.Added.md', '.added.md', 'x.added.txt']) {
    assert.equal(parseFragmentName(name), null, name);
  }
});

test('without fragments the changelog is passed on exactly as it is', () => {
  assert.equal(assembleChangelog({ changelog: base, fragments: [], repo: 'o/r' }), base);
});

test('fragments join their category, newest first, with a link from the pull request', () => {
  const out = assembleChangelog({
    changelog: base,
    repo: 'o/r',
    fragments: [
      fragment('older.added.md', 'An older feature.\n', '7', 10),
      fragment('newer.added.md', 'A newer feature.', '8', 20),
      fragment('crash.fixed.md', '- A crash fix.', undefined, 30),
      fragment('new-category.removed.md', 'Something is gone.', '9', 40),
    ],
  });
  const added = out.split('### Added')[1].split('###')[0];
  assert.deepEqual(added.trim().split('\n\n'), [
    '- Direct bullet.',
    '- A newer feature. ([#8](https://github.com/o/r/pull/8))',
    '- An older feature. ([#7](https://github.com/o/r/pull/7))',
  ]);
  assert.match(out, /### Fixed\n\n- Direct fix\.\n\n- A crash fix\.\n/);
  assert.match(out, /### Removed\n\n- Something is gone\. \(\[#9\]/);
  // Everything after Unreleased is left alone.
  assert.ok(out.endsWith(base.slice(base.indexOf('## [0.1.5]'))));
});

test('a fragment can run over several lines and already name its pull request', () => {
  const out = assembleChangelog({
    changelog: base,
    repo: 'o/r',
    fragments: [
      fragment('long.changed.md', 'First line,\ncontinued here.\n\nA second paragraph.', '5'),
      fragment('linked.changed.md', 'Done. ([#6](https://github.com/o/r/pull/6))', '6'),
    ],
  });
  assert.ok(out.includes('- First line,\n  continued here.\n\n  A second paragraph. ([#5](https://github.com/o/r/pull/5))'));
  assert.equal(out.split('([#6]').length, 2, 'the link is not added twice');
});

test('a fragment that is empty or badly named stops the release rather than being dropped', () => {
  assert.throws(() => assembleChangelog({ changelog: base, repo: 'o/r', fragments: [fragment('empty.added.md', '  \n')] }), /empty/);
  assert.throws(() => assembleChangelog({ changelog: base, repo: 'o/r', fragments: [fragment('oops.md', 'x')] }), /oops\.md/);
});

test('release notes list a fragment once, and not again after the release it shipped in', () => {
  const shipped = assembleChangelog({ changelog: base, repo: 'o/r', fragments: [fragment('a.added.md', 'Feature A.', '1', 1)] });
  const later = assembleChangelog({
    changelog: base,
    repo: 'o/r',
    fragments: [fragment('a.added.md', 'Feature A.', '1', 1), fragment('b.added.md', 'Feature B.', '2', 2)],
  });
  assert.match(releaseNotes(shipped), /Feature A\./);
  assert.equal(releaseNotes(later, shipped), '### Added\n\n- Feature B. ([#2](https://github.com/o/r/pull/2))\n');
  // A baseline that predates the fragments (a tag with only CHANGELOG.md) works the same.
  assert.match(releaseNotes(later, base), /Feature B\.[\s\S]*Feature A\./);
});

test('archiving a release writes its fragments into the dated section', () => {
  const shipped = assembleChangelog({ changelog: base, repo: 'o/r', fragments: [fragment('a.added.md', 'Feature A.', '1', 1)] });
  const out = recordRelease({ current: base, shipped, version: '0.1.6', repo: 'o/r', date: '2026-11-12' });
  const [unreleased, release] = out.split('## [0.1.6] - 2026-11-12');
  assert.match(release, /- Feature A\. \(\[#1\]\(https:\/\/github\.com\/o\/r\/pull\/1\)\)/);
  assert.doesNotMatch(unreleased, /Feature A/);
});

// A real repository, to read what git knows about the fragments.
function repository() {
  const dir = mkdtempSync(join(tmpdir(), 'gitcraft-fragments-'));
  const git = (...args) => execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: dir, encoding: 'utf8' });
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'start');
  git('tag', 'start');
  mkdirSync(join(dir, FRAGMENT_DIR));
  const add = (name, text, subject) => {
    writeFileSync(join(dir, FRAGMENT_DIR, name), text);
    git('add', '-A');
    git('commit', '-q', '-m', subject);
  };
  return { dir, git, add };
}

test('the pull request comes from the merge commit that added the fragment', () => {
  const { dir, git, add } = repository();
  try {
    writeFileSync(join(dir, FRAGMENT_DIR, 'README.md'), 'About fragments.\n');
    add('one.added.md', 'Feature one.\n', 'feat(a): one (#12)');
    add('two.fixed.md', 'Fix two.\n', 'fix(b): two without a number');
    add('three.changed.md', 'Change three.\n', 'feat: three (#13)');
    // Editing a fragment later does not make that commit its source.
    writeFileSync(join(dir, FRAGMENT_DIR, 'one.added.md'), 'Feature one, reworded.\n');
    git('commit', '-q', '-a', '-m', 'docs: reword (#99)');
    add('.hidden.added.md', 'Never.\n', 'feat: hidden (#14)');

    const found = readFragmentsAt('HEAD', dir);
    assert.deepEqual(found.map((f) => [f.name, f.pr]).sort(), [['one.added.md', '12'], ['three.changed.md', '13'], ['two.fixed.md', undefined]]);
    assert.equal(found.find((f) => f.name === 'one.added.md').text, 'Feature one, reworded.\n');
    assert.ok(found.every((f) => f.time > 0));
    // A revision before any fragment existed has none.
    assert.deepEqual(readFragmentsAt('start', dir), []);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('retiring a release removes the fragments it shipped and keeps what was edited since', () => {
  const { dir, add } = repository();
  try {
    add('shipped.added.md', 'Shipped.\n', 'feat: shipped (#1)');
    add('edited.added.md', 'Before.\n', 'feat: edited (#2)');
    writeFileSync(join(dir, FRAGMENT_DIR, 'edited.added.md'), 'After.\n');
    writeFileSync(join(dir, FRAGMENT_DIR, 'newer.added.md'), 'Not in that release.\n');
    const removed = retireFragments('HEAD', dir);
    assert.deepEqual(removed.sort(), ['shipped.added.md']);
    assert.deepEqual(readdirSync(join(dir, FRAGMENT_DIR)).sort(), ['edited.added.md', 'newer.added.md']);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('every fragment in this repository is named so the release can read it', () => {
  const folder = join(dirname(fileURLToPath(import.meta.url)), '..', FRAGMENT_DIR);
  assert.ok(existsSync(folder), `${FRAGMENT_DIR} is missing`);
  for (const name of readdirSync(folder)) {
    if (name === 'README.md' || name.startsWith('.')) continue;
    assert.ok(parseFragmentName(name), `${FRAGMENT_DIR}/${name} must be named <slug>.<category>.md`);
    assert.ok(readFileSync(join(folder, name), 'utf8').trim(), `${FRAGMENT_DIR}/${name} is empty`);
  }
});
