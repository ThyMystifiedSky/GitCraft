"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");
const { EventEmitter } = require("node:events");
const { run, ids } = require("../extension");
const manifest = require("../package.json");

function fixture() {
    const rootUri = { scheme: "file", fsPath: path.resolve("one & two") };
    const file = { scheme: "file", fsPath: path.join(rootUri.fsPath, "a b.txt") };
    const repo = { rootUri, status: async () => {}, state: {} };
    const git = { repositories: [repo], getRepository: uri => uri === file ? repo : null,
        toGitUri: (uri, ref) => ({ uri, ref }) };
    const settings = { globalValue: process.execPath, workspaceValue: "untrusted" };
    const calls = [];
    const vs = {
        l10n: { t: text => text }, env: {},
        workspace: { isTrusted: true, getConfiguration: () => ({ inspect: () => settings }) },
        window: { activeTextEditor: { document: { uri: file } }, showQuickPick: async rows => rows[0] },
        commands: { executeCommand: async (...args) => calls.push(args) },
        extensions: { getExtension: () => ({ activate: async () => ({ getAPI: () => git }) }) }
    };
    return { vs, repo, git, settings, file, calls };
}

test("all commands are registered and the executable is user-only", () => {
    assert.deepEqual(manifest.contributes.commands.map(c => c.command), ids);
    assert.equal(manifest.contributes.configuration.properties["gitcraft.executablePath"].scope, "application");
});

test("launch uses the repository root as a single argument without a shell", async () => {
    const { vs, repo } = fixture();
    let unref = false;
    await run(vs, ids[0], undefined, (program, args, options) => {
        assert.equal(program, process.execPath);
        assert.deepEqual(args, ["--", repo.rootUri.fsPath]);
        assert.equal(options.shell, false);
        const child = new EventEmitter();
        child.unref = () => { unref = true; };
        process.nextTick(() => child.emit("spawn"));
        return child;
    });
    assert.ok(unref);
});

test("reject relative executables, untrusted folders and remote hosts", async () => {
    const { vs, settings } = fixture();
    settings.globalValue = "./local.exe";
    await assert.rejects(run(vs, ids[0]), /Executable Path/);
    vs.workspace.isTrusted = false;
    await assert.rejects(run(vs, ids[0]), /trusted local/);
    vs.workspace.isTrusted = true;
    vs.env.remoteName = "ssh-remote";
    await assert.rejects(run(vs, ids[0]), /trusted local/);
});

test("a cancelled multi-root choice never starts the app", async () => {
    const { vs, git, repo } = fixture();
    git.repositories.push(repo);
    vs.window.activeTextEditor = undefined;
    vs.window.showQuickPick = async () => undefined;
    await run(vs, ids[0], undefined, () => assert.fail("unexpected launch"));
});

test("history compares against the selected commit and stays on the requested path", async () => {
    const { vs, file, calls, repo } = fixture();
    const hash = "a".repeat(40);
    repo.log = async options => {
        assert.deepEqual(options, { path: file.fsPath, maxEntries: 50 });
        return [{ message: "sample\nbody", hash }];
    };
    await run(vs, ids[2], file);
    assert.deepEqual(calls[0].slice(0, 3), ["vscode.diff", { uri: file, ref: hash }, file]);
    await assert.rejects(run(vs, ids[2], { scheme: "file" }), /outside/);
});

test("changes distinguish staged and unstaged paths and open deleted files at HEAD", async () => {
    const { vs, file, calls, repo } = fixture();
    repo.state.indexChanges = [{ uri: file, status: 2 }];
    repo.state.workingTreeChanges = [{ uri: file, status: 5 }];
    vs.window.showQuickPick = async rows => {
        assert.deepEqual(rows.map(row => row.description), ["Staged", "Working tree"]);
        return rows[0];
    };
    await run(vs, ids[1]);
    assert.deepEqual(calls[0], ["vscode.open", { uri: file, ref: "HEAD" }]);
});
