// The extension in a real VS Code, with the real language server and the real compiler.

import * as assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as vscode from 'vscode';
import type { Api } from '../../src/extension';

const folder = vscode.workspace.workspaceFolders![0]!.uri.fsPath;
const uri = (name: string): vscode.Uri => vscode.Uri.file(path.join(folder, name));
const command = vscode.commands.executeCommand;

let api: Api;

/** Wait until something is true. */
async function until<T>(what: string, look: () => T | undefined | Promise<T | undefined>): Promise<T> {
    const end = Date.now() + 40_000;
    while (Date.now() < end) {
        const found = await look();
        if (found !== undefined && found !== false) {
            return found;
        }
        await new Promise((r) => setTimeout(r, 50));
    }
    throw new Error(`waited in vain for ${what}`);
}

async function open(name: string): Promise<vscode.TextEditor> {
    const document = await vscode.workspace.openTextDocument(uri(name));
    return vscode.window.showTextDocument(document);
}

/** Replace the text of the file in front. */
async function write(editor: vscode.TextEditor, text: string): Promise<void> {
    const all = new vscode.Range(0, 0, editor.document.lineCount, 0);
    assert.ok(await editor.edit((e) => e.replace(all, text)));
}

/** The position of the `|` in a piece of the text. */
function at(document: vscode.TextDocument, piece: string): vscode.Position {
    const start = document.getText().indexOf(piece.replace('|', ''));
    assert.ok(start >= 0, `no ${piece} in the text`);
    return document.positionAt(start + piece.indexOf('|'));
}

function problems(name: string): vscode.Diagnostic[] {
    return vscode.languages.getDiagnostics(uri(name));
}

type Ended = { code: number | undefined; name: string };

/** Start a task and wait for its exit code; undefined when Windows never started the program. */
async function once(
    start: () => Thenable<unknown>,
    choose: () => Promise<void>,
): Promise<Ended | undefined> {
    const listeners: vscode.Disposable[] = [];
    try {
        let given = false;
        let reported = false;
        let pid: number | undefined;
        const ended = new Promise<Ended | undefined>((resolve) => {
            listeners.push(
                vscode.tasks.onDidStartTask(() => (given = true)),
                vscode.tasks.onDidStartTaskProcess((e) => {
                    reported = true;
                    pid = e.processId;
                }),
                // For a program that was never started VS Code reports a start too, right before the end, but
                // without the number of a process. With a number it did run, and then its end counts.
                vscode.tasks.onDidEndTaskProcess((e) => {
                    const never = e.exitCode === undefined && !pid;
                    resolve(never ? undefined : { code: e.exitCode, name: e.execution.task.name });
                }),
            );
        });
        const started = start();
        await choose();
        await started;
        const lost = new Promise<undefined>((resolve, reject) => {
            const look = (): void => {
                if (!given) {
                    reject(new Error('the command started no task')); // that is our mistake
                } else if (!reported) {
                    resolve(undefined);
                }
            };
            const timer = setTimeout(look, 20_000);
            listeners.push({ dispose: () => clearTimeout(timer) });
        });
        return await Promise.race([ended, lost]);
    } finally {
        listeners.forEach((l) => l.dispose());
    }
}

/**
 * The same for a command (or a task that is there), and once more only when the program was never started.
 * `choose` answers what the command asks.
 *
 * When Windows does not start a program (a virus scanner still reads it, there is no memory left), VS Code
 * says so in the terminal only: the task ends without an exit code, or never ends. That says nothing about the
 * extension. A program that did run is never started again, however it ended.
 */
async function task(
    what: string | vscode.Task,
    choose = async (): Promise<void> => undefined,
): Promise<Ended> {
    const start = (): Thenable<unknown> =>
        typeof what === 'string' ? command(what) : vscode.tasks.executeTask(what);
    for (let turn = 1; ; turn++) {
        const result = await once(start, choose);
        if (result) {
            return result;
        }
        assert.ok(turn < 3, 'three times in a row the program of the task was not started');
        console.warn('the program of the task was not started, once more');
        vscode.tasks.taskExecutions.forEach((t) => t.terminate());
        await new Promise((r) => setTimeout(r, 1000));
    }
}

const tests = (): void => {
    before(async () => {
        const extension = vscode.extensions.getExtension<Api>('aaronmcgeo.scepter-lang');
        assert.ok(extension);
        await open('main.scep');
        api = await extension.activate();
        await until('the server', () => api.isRunning());
    });

    afterEach(async () => {
        await command('workbench.action.files.revert');
    });

    it('knows .scep files', async () => {
        const editor = await open('main.scep');
        assert.equal(editor.document.languageId, 'scepter');
        assert.equal(editor.options.tabSize, 4);
    });

    it('registers every command it promises', async () => {
        const manifest = vscode.extensions.getExtension('aaronmcgeo.scepter-lang')!.packageJSON;
        const known = await vscode.commands.getCommands(true);
        for (const { command: id } of manifest.contributes.commands) {
            assert.ok(known.includes(id), id);
        }
    });

    it('shows errors while typing, and takes them away', async () => {
        const editor = await open('main.scep');
        await write(editor, 'def main():\n    total = 1\n    print(totl)\n');
        const found = await until('an error', () => {
            const all = problems('main.scep');
            return all.length > 0 ? all : undefined;
        });
        // The code is a link to its explanation.
        const code = found[0]!.code as { value: string; target: vscode.Uri };
        assert.equal(code.value, 'E0301');
        assert.match(code.target.toString(), /errors\.md#e0301-undefined-name$/);
        assert.match(found[0]!.message, /did you mean `total`/);
        await command('workbench.action.files.revert');
        await until('no errors', () => problems('main.scep').length === 0);
    });

    it('fixes a misspelled name', async () => {
        const editor = await open('main.scep');
        await write(editor, 'def main():\n    total = 1\n    print(totl)\n');
        await until('an error', () => problems('main.scep').length > 0);
        // VS Code cancels this request when another extension registers its quick fixes meanwhile; then ask again.
        const actions = await until('quick fixes', async () => {
            try {
                return await command<vscode.CodeAction[]>(
                    'vscode.executeCodeActionProvider',
                    editor.document.uri,
                    problems('main.scep')[0]!.range,
                );
            } catch (e) {
                if (e instanceof Error && e.message === 'Canceled') {
                    return undefined;
                }
                throw e;
            }
        });
        const fix = actions.find((a) => a.title === 'Change to `total`');
        assert.ok(fix?.edit, actions.map((a) => a.title).join());
        assert.ok(await vscode.workspace.applyEdit(fix.edit));
        assert.match(editor.document.getText(), /print\(total\)/);
    });

    it('shows shapes and documentation on hover', async () => {
        const { document } = await open('main.scep');
        const hover = async (piece: string): Promise<string> => {
            const found = await command<vscode.Hover[]>(
                'vscode.executeHoverProvider',
                document.uri,
                at(document, piece),
            );
            const contents = found.flatMap((h) => h.contents);
            return contents.map((c) => (typeof c === 'string' ? c : c.value)).join('\n');
        };
        assert.match(await hover('|x = orb'), /Tensor\[f32, 2, 4\]/);
        assert.match(await hover('p.|length'), /How far it is from the origin/);
    });

    it('completes after a dot on an unfinished line', async () => {
        const editor = await open('main.scep');
        const text = editor.document.getText().replace('print(p.length(), x.size(1))', 'print(p.');
        await write(editor, text);
        const { document } = editor;
        const list = await command<vscode.CompletionList>(
            'vscode.executeCompletionItemProvider',
            document.uri,
            at(document, 'print(p.|'),
            '.',
        );
        const names = list.items.map((i) => (typeof i.label === 'string' ? i.label : i.label.label));
        assert.deepEqual(names.slice().sort(), ['length', 'x', 'y']);
    });

    it('goes to a definition in another file and renames it', async () => {
        const { document } = await open('main.scep');
        const where = at(document, 'p.|length');
        const found = await command<(vscode.Location | vscode.LocationLink)[]>(
            'vscode.executeDefinitionProvider',
            document.uri,
            where,
        );
        const target = found[0]!;
        const file = 'targetUri' in target ? target.targetUri : target.uri;
        assert.equal(path.basename(file.fsPath), 'geo.scep');
        const edit = await command<vscode.WorkspaceEdit>(
            'vscode.executeDocumentRenameProvider',
            document.uri,
            where,
            'size',
        );
        const files = edit.entries().map(([u]) => path.basename(u.fsPath));
        assert.deepEqual(files.sort(), ['geo.scep', 'main.scep']);
    });

    it('formats', async () => {
        const editor = await open('main.scep');
        await write(editor, 'def main():\n  x=1\n  print( x )\n');
        await command('scepter.format');
        assert.equal(editor.document.getText(), 'def main():\n    x = 1\n    print(x)\n');
    });

    it('shows inlay hints until they are turned off', async () => {
        const { document } = await open('main.scep');
        const all = new vscode.Range(0, 0, document.lineCount, 0);
        const hints = async (): Promise<string[]> => {
            const found = await command<vscode.InlayHint[]>(
                'vscode.executeInlayHintProvider',
                document.uri,
                all,
            );
            return found.map((h) => String(h.label));
        };
        await until('the hint', async () => (await hints()).includes(': Tensor[f32, 2, 4]'));
        const settings = vscode.workspace.getConfiguration('scepter');
        await settings.update('inlayHints.shapes', false, vscode.ConfigurationTarget.Workspace);
        await until('no hint', async () => (await hints()).length === 0);
        await settings.update('inlayHints.shapes', undefined, vscode.ConfigurationTarget.Workspace);
    });

    it('runs, checks and builds the file', async function () {
        // With an empty cache four programs are built here, and the runtime for each way of building.
        this.timeout(240_000);
        await open('main.scep');
        assert.deepEqual(await task('scepter.run'), { code: 0, name: 'run main.scep' });
        assert.deepEqual(await task('scepter.check'), { code: 0, name: 'check main.scep' });
        await open('crash.scep');
        assert.equal((await task('scepter.run')).code, 70, 'an error while it runs');
        await open('main.scep');
        const built = await task('scepter.build', async () => {
            await new Promise((r) => setTimeout(r, 1000)); // until the choice is there
            await command('workbench.action.quickOpenSelectNext');
            await command('workbench.action.acceptSelectedQuickOpenItem');
        });
        assert.deepEqual(built, { code: 0, name: 'build main.scep (release)' });
        const suffix = process.platform === 'win32' ? '.exe' : '';
        assert.ok(fs.existsSync(path.join(folder, `main${suffix}`)));
    });

    it('saves before it runs', async () => {
        const editor = await open('crash.scep');
        const old = editor.document.getText();
        await write(editor, 'def main():\n    print(1)\n');
        assert.equal((await task('scepter.run')).code, 0);
        await write(editor, old);
        await editor.document.save();
    });

    it('offers tasks, and understands tasks.json', async () => {
        await open('main.scep');
        const offered = await vscode.tasks.fetchTasks({ type: 'scepter' });
        const names = offered.map((t) => t.name);
        assert.ok(names.includes('build main.scep (release)'), names.join());
        const written = {
            version: '2.0.0',
            tasks: [{ type: 'scepter', command: 'check', file: 'crash.scep', label: 'mine' }],
        };
        fs.writeFileSync(path.join(folder, '.vscode', 'tasks.json'), JSON.stringify(written));
        const mine = await until('the task from tasks.json', async () => {
            const all = await vscode.tasks.fetchTasks();
            return all.find((t) => t.name === 'mine');
        });
        assert.equal((await task(mine)).code, 0);
    });

    it('puts the errors of a task into the Problems panel, for files that are not open', async () => {
        fs.writeFileSync(path.join(folder, 'broken.scep'), 'def main():\n    print(nope)\n');
        const check = new vscode.Task(
            { type: 'scepter', command: 'check', file: 'broken.scep' },
            vscode.workspace.workspaceFolders![0]!,
            'check broken',
            'scepter',
            new vscode.ProcessExecution(
                vscode.workspace.getConfiguration('scepter').get<string>('compilerPath')!,
                ['check', 'broken.scep'],
                { cwd: folder },
            ),
            '$scepter',
        );
        await vscode.tasks.executeTask(check);
        const [found] = await until('the problem', () => {
            const all = problems('broken.scep');
            return all.length > 0 ? all : undefined;
        });
        assert.equal(found!.message, 'cannot find `nope`');
        assert.equal(found!.range.start.line, 1);
        assert.equal(found!.range.start.character, 10);
    });

    it('shows the generated code and the report', async () => {
        const shown = async (id: string, name: string): Promise<string> => {
            await open('main.scep');
            await command(id);
            return until(name, () => {
                const all = vscode.workspace.textDocuments;
                const made = all.find((d) => d.uri.path === `/${name}`);
                return made?.getText() || undefined;
            });
        };
        assert.match(await shown('scepter.emitC', 'main.c'), /int main\(int argc, char \*\*argv\)/);
        // LLVM IR needs clang. With another C compiler: a clear error, and the command still ends.
        const compiler = vscode.workspace.getConfiguration('scepter').get<string>('compilerPath')!;
        const direct = spawnSync(compiler, ['emit-llvm', 'main.scep'], { cwd: folder, encoding: 'utf8' });
        if (direct.status === 0) {
            assert.match(await shown('scepter.emitLlvm', 'main.ll'), /^define /m);
        } else {
            assert.match(direct.stderr, /the LLVM back end needs clang/);
            await open('main.scep');
            await command('scepter.emitLlvm');
            const made = vscode.workspace.textDocuments.map((d) => d.uri.path);
            assert.ok(!made.includes('/main.ll'), 'nothing is shown');
        }
        const report = await shown('scepter.showVizierReport', 'main (Vizier report).txt');
        assert.match(report, /main/);
    });

    it('shows the version and the back end in the status bar', async () => {
        await open('main.scep');
        await until('the status', () => /^Scepter \d+\.\d+\.\d+(-[\w.]+)? \(auto\)$/.test(api.status.text));
        const settings = vscode.workspace.getConfiguration('scepter');
        await settings.update('backend', 'c', vscode.ConfigurationTarget.Workspace);
        await until('the new back end', () => api.status.text.endsWith('(c)'));
        assert.equal((await task('scepter.run')).code, 0);
        await settings.update('backend', undefined, vscode.ConfigurationTarget.Workspace);
        await settings.update('device', 'cpu', vscode.ConfigurationTarget.Workspace);
        await until('the device', () => api.status.text.endsWith('(auto, no GPU)'));
        await settings.update('device', undefined, vscode.ConfigurationTarget.Workspace);
    });

    it('starts the server again', async () => {
        await command('scepter.restartServer');
        assert.ok(api.isRunning());
        const { document } = await open('main.scep');
        const symbols = await command<vscode.DocumentSymbol[]>(
            'vscode.executeDocumentSymbolProvider',
            document.uri,
        );
        assert.deepEqual(symbols.map((s) => s.name), ['main']);
    });
};

// TEST_REPEAT=50 looks for tests that fail now and then.
for (let turn = Number(process.env['TEST_REPEAT'] ?? 1); turn > 0; turn--) {
    describe('Scepter', tests);
}
