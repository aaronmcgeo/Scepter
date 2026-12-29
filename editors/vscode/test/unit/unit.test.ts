// What can be tested without an editor: where programs are looked for, command lines, the problem matcher,
// and that the grammar knows every word of the compiler.

import * as assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { after, beforeEach, test } from 'node:test';
import { register, system } from '../../src/explorer';
import type { ExtensionContext, LogOutputChannel } from 'vscode';
import { Installer, compare, installer, matches, numbers, start, stop } from '../../src/install';
import { commandLine, deviceEnv } from '../../src/tasks';
import { NEVER, PLATFORM, copyForRunning, find, installFolder, installedIn, whyMissing } from '../../src/tools';
import { state } from './vscode';

const extension = path.resolve(__dirname, '../../..');
const repo = path.resolve(extension, '../..');
const base = fs.mkdtempSync(path.join(os.tmpdir(), 'scepter unit '));
const exe = process.platform === 'win32' ? '.exe' : '';

function make(...parts: string[]): string {
    const file = path.join(base, ...parts) + exe;
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, parts.join('/'));
    return file;
}

const inFolder = make('folder', 'target', 'release', 'scepter-lsp');
const onPath = make('bin', 'scepter-lsp');
const chosen = make('chosen', 'server');

beforeEach(() => {
    state.settings = {};
    state.folders = [path.join(base, 'folder')];
    state.trusted = true;
    state.shown = [];
    state.answer = undefined;
    process.env['PATH'] = path.join(base, 'bin');
});
after(() => fs.rmSync(base, { recursive: true, force: true }));

test('the setting comes first, then a build in the folder, then the PATH', () => {
    assert.deepEqual(find('scepter-lsp'), { path: inFolder, from: 'folder' });
    state.settings = { serverPath: chosen };
    assert.deepEqual(find('scepter-lsp'), { path: chosen, from: 'setting' });
    state.settings = { serverPath: path.relative(path.join(base, 'folder'), chosen) };
    assert.equal(find('scepter-lsp')?.path, chosen, 'relative to the folder');
    state.settings = {};
    state.folders = [];
    assert.deepEqual(find('scepter-lsp'), { path: onPath, from: 'path' });
    process.env['PATH'] = '';
    assert.equal(find('scepter-lsp'), undefined);
});

test('the server of the extension comes after a build in the folder and before the PATH', () => {
    const own = make('extension', 'server', PLATFORM, 'scepter-lsp');
    installedIn(path.join(base, 'extension'));
    try {
        assert.equal(find('scepter-lsp')?.path, inFolder);
        state.trusted = false;
        assert.deepEqual(find('scepter-lsp'), { path: own, from: 'extension' });
        process.env['PATH'] = '';
        assert.equal(find('scepter'), undefined, 'there is no compiler in it');
    } finally {
        installedIn(path.join(base, 'nowhere'));
    }
});

test('a package for another system: no server, and a message that says so', () => {
    make('foreign', 'server', 'plan9-mips', 'scepter-lsp');
    installedIn(path.join(base, 'foreign'));
    state.folders = [];
    process.env['PATH'] = '';
    assert.equal(find('scepter-lsp'), undefined);
    assert.match(whyMissing('scepter-lsp'), new RegExp(`no language server for ${PLATFORM}`));
});

test('nothing from a folder that is not trusted is run', () => {
    state.trusted = false;
    assert.deepEqual(find('scepter-lsp'), { path: onPath, from: 'path' });
    process.env['PATH'] = '';
    assert.equal(find('scepter-lsp'), undefined);
});

test('relative entries of the PATH are not used', () => {
    state.folders = [];
    const before = process.cwd();
    process.chdir(path.join(base, 'bin'));
    try {
        process.env['PATH'] = ['', '.', 'bin'].join(path.delimiter);
        assert.equal(find('scepter-lsp'), undefined);
    } finally {
        process.chdir(before);
    }
});

test('a setting that points to nothing is reported, not replaced', () => {
    state.settings = { serverPath: path.join(base, 'gone') };
    assert.equal(find('scepter-lsp'), undefined);
    assert.match(whyMissing('scepter-lsp'), /scepter\.serverPath points to .*gone/);
});

test('a server from the folder runs as a copy, and old copies go away', () => {
    const storage = path.join(base, 'storage');
    const first = copyForRunning(inFolder, storage);
    assert.notEqual(first, inFolder);
    assert.equal(fs.readFileSync(first, 'utf8'), 'folder/target/release/scepter-lsp');
    assert.equal(copyForRunning(inFolder, storage), first, 'the same build is copied once');
    fs.utimesSync(inFolder, new Date(), new Date(Date.now() + 5000));
    const second = copyForRunning(inFolder, storage);
    assert.notEqual(second, first);
    assert.deepEqual(fs.readdirSync(storage), [path.basename(second)]);
});

test('command lines', () => {
    const task = { type: 'scepter', file: 'a b.scep' } as const;
    assert.deepEqual(commandLine({ ...task, command: 'run' }, 'a b.scep'), ['run', 'a b.scep']);
    state.settings = { backend: 'c' };
    assert.deepEqual(
        commandLine({ ...task, command: 'run', release: true, args: ['x', '--y'] }, 'a b.scep'),
        ['run', 'a b.scep', '--backend', 'c', '--release', '--', 'x', '--y'],
    );
    assert.deepEqual(commandLine({ ...task, command: 'check' }, 'a.scep'), ['check', 'a.scep']);
});

test('the device is part of the environment', () => {
    state.settings = {};
    assert.deepEqual(deviceEnv(), {});
    state.settings = { device: 'cpu' };
    assert.deepEqual(deviceEnv(), { SCEPTER_GPU: 'off' });
});

interface Matcher {
    pattern: { regexp: string }[];
}

test('the problem matcher reads what the compiler prints', () => {
    const manifest = JSON.parse(fs.readFileSync(path.join(extension, 'package.json'), 'utf8'));
    const [matcher] = manifest.contributes.problemMatchers as Matcher[];
    // The three messages of the documentation, which a test of the compiler compares with its output.
    const text = fs.readFileSync(path.join(repo, 'docs/error-showcase.md'), 'utf8');
    const lines = text.split(/\r?\n/);
    const [head, place] = matcher!.pattern.map((p) => new RegExp(p.regexp));
    const found = lines.flatMap((line, i) => {
        const a = head!.exec(line);
        const b = a && place!.exec(lines[i + 1] ?? '');
        return b ? [`${a[1]} ${b[1]}:${b[2]}:${b[3]} ${a[2]}`] : [];
    });
    assert.deepEqual(found, [
        'E0401 examples/16_error_types.scep:8:21 mismatched types',
        'E0301 examples/17_error_names.scep:8:11 cannot find `totl`',
        'E0405 examples/18_error_match.scep:13:11 non-exhaustive match',
    ]);
});

test('the grammar and the snippets know the words of the compiler', () => {
    const read = (file: string): string => fs.readFileSync(path.join(repo, file), 'utf8');
    const tokens = read('compiler/scepter-syntax/src/tokens.rs');
    const keywords = [...tokens.matchAll(/^\s+"(\w+)" => K::/gm)].map((m) => m[1]!);
    const list = /RESERVED: &\[&str\] = &\[([^\]]*)\]/.exec(tokens)![1]!;
    const reserved = [...list.matchAll(/"(\w+)"/g)].map((m) => m[1]!);
    assert.ok(keywords.length >= 29 && reserved.length >= 19);
    const grammar = read('editors/vscode/syntaxes/scepter.tmLanguage.json');
    for (const word of [...keywords, ...reserved]) {
        assert.ok(new RegExp(`[(|:]${word}[|)]`).test(grammar), `${word} is missing`);
    }
});

test('the Windows Explorer gets the icon', { skip: process.platform !== 'win32' }, async () => {
    // A key of its own: the file types of whoever runs the tests stay as they are.
    const classes = `HKCU\\Software\\ScepterTest${process.pid}`;
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'scepter icon '));
    const read = (key: string): string =>
        execFileSync(system('reg.exe'), ['query', `${classes}\\${key}`, '/ve'], { encoding: 'utf8' });
    try {
        const editor = 'C:\\Program Files\\VS Code\\Code.exe';
        await register(classes, 'images/scep-file.ico', path.join(folder, 'new'), editor);
        const icon = path.join(folder, 'new', 'scep-file.ico');
        assert.deepEqual(fs.readFileSync(icon), fs.readFileSync('images/scep-file.ico'));
        assert.ok(read('.scep').includes('Scepter.SourceFile'));
        assert.ok(read('Scepter.SourceFile\\DefaultIcon').includes(icon));
        const open = read('Scepter.SourceFile\\shell\\open\\command');
        assert.ok(open.includes(`"${editor}" "%1"`), open);
    } finally {
        execFileSync(system('reg.exe'), ['delete', classes, '/f']);
        fs.rmSync(folder, { recursive: true });
    }
});

// ---- getting the compiler ----

test('versions are compared as numbers', () => {
    assert.deepEqual(numbers('v0.6.0-rc.1'), [0, 6, 0]);
    assert.equal(numbers('main'), undefined);
    assert.ok(compare('0.9.0', 'v0.10.0') < 0 && compare('1.0.0', '0.9.9') > 0);
    assert.equal(compare('v0.6.0', '0.6.0'), 0);
    assert.equal(compare('undefined', '0.6.0'), 0, 'no version is no reason for a message');
    assert.ok(compare('0.6.0-rc.1', 'v0.6.0') < 0 && compare('0.6.0', '0.6.0-rc.1') > 0 && compare('0.6.0-rc.1', '0.5.9') > 0);
    assert.ok(matches('0.6.3', '0.6.0') && !matches('0.5.0', '0.6.0') && !matches('1.6.0', '0.6.0'));
});

test('an installed compiler is found without a new PATH', () => {
    const before = { local: process.env['LOCALAPPDATA'], home: process.env['HOME'] };
    process.env['LOCALAPPDATA'] = path.join(base, 'local');
    process.env['HOME'] = path.join(base, 'home');
    try {
        process.env['PATH'] = '';
        state.folders = [];
        assert.equal(find('scepter'), undefined);
        const file = path.join(installFolder(), 'scepter') + exe;
        assert.ok(file.startsWith(base), file);
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, '');
        assert.deepEqual(find('scepter'), { path: file, from: 'installed' });
        // An old one on the PATH: after an update, the new one is used.
        make('old', 'scepter');
        process.env['PATH'] = path.join(base, 'old');
        assert.deepEqual(find('scepter'), { path: file, from: 'installed' });
    } finally {
        process.env['LOCALAPPDATA'] = before.local;
        process.env['HOME'] = before.home;
        if (before.home === undefined) delete process.env['HOME'];
        if (before.local === undefined) delete process.env['LOCALAPPDATA'];
    }
});

test('the installer is the one from the repository', () => {
    const { args } = installer(path.join(repo, 'install'));
    const script = args.at(-1);
    assert.ok(script !== undefined && fs.existsSync(script), args.join(' '));
});

function installerFor(kept: Map<string, unknown>, own: string): Installer {
    const context = {
        subscriptions: [],
        extensionPath: path.join(base, 'extension'),
        extension: { id: 'x', packageJSON: { version: own } },
        globalState: {
            get: (name: string, otherwise: unknown) => kept.get(name) ?? otherwise,
            update: async (name: string, value: unknown) => void kept.set(name, value),
        },
    } as unknown as ExtensionContext;
    const log = { info: () => undefined } as unknown as LogOutputChannel;
    return new Installer(context, log, async () => undefined);
}

/** What the extension says after the start of an editor, with this state of the editor. */
async function look(kept: Map<string, unknown>, own: string): Promise<typeof state.shown> {
    state.shown = [];
    await installerFor(kept, own).look();
    return state.shown;
}

/** With a home folder in which nothing is installed. */
async function withHome(name: string, work: () => Promise<void>): Promise<void> {
    const before = { local: process.env['LOCALAPPDATA'], home: process.env['HOME'] };
    process.env['LOCALAPPDATA'] = process.env['HOME'] = path.join(base, name);
    try {
        await work();
    } finally {
        delete process.env['LOCALAPPDATA'];
        delete process.env['HOME'];
        if (before.local !== undefined) process.env['LOCALAPPDATA'] = before.local;
        if (before.home !== undefined) process.env['HOME'] = before.home;
    }
}

test('after an installation the new compiler is used, also when another one was located', async () => {
    const scripts = path.join(base, 'extension', 'install');
    fs.mkdirSync(scripts, { recursive: true });
    fs.writeFileSync(path.join(scripts, 'install.ps1'), 'exit 0');
    fs.writeFileSync(path.join(scripts, 'install.sh'), 'exit 0');
    await withHome('updated', async () => {
        state.folders = [];
        state.settings = { compilerPath: make('chosen', 'old') };
        assert.equal(await installerFor(new Map(), '0.6.0').install(), false, 'nothing was installed');
        const file = path.join(installFolder(), 'scepter') + exe;
        fs.mkdirSync(path.dirname(file), { recursive: true });
        fs.writeFileSync(file, '');
        for (const located of [make('chosen', 'old'), path.join(base, 'gone')]) {
            state.settings = { compilerPath: located };
            assert.equal(await installerFor(new Map(), '0.6.0').install(), true);
            assert.deepEqual(find('scepter'), { path: file, from: 'installed' });
        }
    });
});

test('an offer that somebody does not want is not made again', async () => {
    const kept = new Map<string, unknown>();
    // node says its version like the compiler does.
    state.settings = { compilerPath: process.execPath };
    for (const own of ['0.6.0', '999.0.0']) {
        state.answer = undefined;
        assert.equal((await look(kept, own)).length, 1, own);
        const again = await look(kept, own);
        assert.ok(again[0]?.buttons.includes(NEVER), 'closed is not never');
        state.answer = NEVER;
        await look(kept, own);
        assert.deepEqual(await look(kept, own), [], own);
    }
    assert.equal((await look(kept, '998.0.0')).length, 1, 'other versions are another question');
    // No compiler at all
    state.settings = {};
    state.folders = [];
    process.env['PATH'] = '';
    await withHome('nobody', async () => {
        assert.equal((await look(kept, '0.6.0')).length, 1);
        assert.deepEqual(await look(kept, '0.6.0'), []);
    });
});

test('the installer does not get the modules of another PowerShell', async () => {
    process.env['PSModulePath'] = 'C:\\Program Files\\PowerShell\\7\\Modules';
    try {
        const child = start(process.execPath, ['-p', 'Object.keys(process.env).join()']);
        let said = '';
        child.stdout.on('data', (d) => (said += d));
        await new Promise((done) => child.on('close', done));
        assert.ok(/PATH/i.test(said) && !/psmodulepath/i.test(said), said);
    } finally {
        delete process.env['PSModulePath'];
    }
});

test('cancelling stops what the installer has started too', async () => {
    // A shell that waits for another program, as the installer waits for curl.
    const wait = path.join(base, 'wait.js');
    fs.writeFileSync(wait, 'console.log(process.pid); setInterval(() => undefined, 1000);');
    process.env['PATH'] = path.dirname(process.execPath);
    const child =
        process.platform === 'win32'
            ? start(path.join(process.env['SystemRoot'] ?? '', 'System32', 'cmd.exe'), ['/d', '/c', 'node', wait])
            : start('/bin/sh', ['-c', 'node "$0"; true', wait]);
    const pid = await new Promise<number>((done) => child.stdout.once('data', (d) => done(Number(d))));
    const lives = (): boolean => {
        try {
            return process.kill(pid, 0);
        } catch {
            return false;
        }
    };
    assert.ok(pid > 0 && lives());
    stop(child);
    for (let i = 0; i < 100 && lives(); i++) {
        await new Promise((done) => setTimeout(done, 100));
    }
    const left = lives();
    if (left) process.kill(pid);
    assert.ok(!left, 'the download would go on');
});
