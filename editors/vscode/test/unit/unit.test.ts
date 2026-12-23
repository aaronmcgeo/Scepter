// What can be tested without an editor: where programs are looked for, command lines, the problem matcher,
// and that the grammar knows every word of the compiler.

import * as assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { after, beforeEach, test } from 'node:test';
import { commandLine, deviceEnv } from '../../src/tasks';
import { PLATFORM, copyForRunning, find, installedIn, whyMissing } from '../../src/tools';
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
    const task = { type: 'scepter', file: 'a b.sct' } as const;
    assert.deepEqual(commandLine({ ...task, command: 'run' }, 'a b.sct'), ['run', 'a b.sct']);
    state.settings = { backend: 'c' };
    assert.deepEqual(
        commandLine({ ...task, command: 'run', release: true, args: ['x', '--y'] }, 'a b.sct'),
        ['run', 'a b.sct', '--backend', 'c', '--release', '--', 'x', '--y'],
    );
    assert.deepEqual(commandLine({ ...task, command: 'check' }, 'a.sct'), ['check', 'a.sct']);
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
        'E0401 examples/16_error_types.sct:8:21 mismatched types',
        'E0301 examples/17_error_names.sct:8:11 cannot find `totl`',
        'E0405 examples/18_error_match.sct:13:11 non-exhaustive match',
    ]);
});

test('the grammar and the snippets know the words of the compiler', () => {
    const read = (file: string): string => fs.readFileSync(path.join(repo, file), 'utf8');
    const tokens = read('compiler/scepter-syntax/src/tokens.rs');
    const keywords = [...tokens.matchAll(/^\s+"(\w+)" => K::/gm)].map((m) => m[1]!);
    const list = /RESERVED: &\[&str\] = &\[([^\]]*)\]/.exec(tokens)![1]!;
    const reserved = [...list.matchAll(/"(\w+)"/g)].map((m) => m[1]!);
    assert.ok(keywords.length >= 27 && reserved.length >= 20);
    const grammar = read('editors/vscode/syntaxes/scepter.tmLanguage.json');
    for (const word of [...keywords, ...reserved]) {
        assert.ok(new RegExp(`[(|:]${word}[|)]`).test(grammar), `${word} is missing`);
    }
});
