// The package as a user gets it, without settings and without a compiler. test/start.ts sets
// SCEPTER_TEST_SERVER: `included`, or `missing` after it has removed the server from the installed package.

import * as assert from 'node:assert/strict';
import * as path from 'node:path';
import * as vscode from 'vscode';
import type { Api } from '../../src/extension';

const included = process.env['SCEPTER_TEST_SERVER'] === 'included';
const folder = vscode.workspace.workspaceFolders![0]!.uri.fsPath;
const main = vscode.Uri.file(path.join(folder, 'main.scep'));
const command = vscode.commands.executeCommand;

async function until(what: string, look: () => boolean | Promise<boolean>): Promise<void> {
    const end = Date.now() + 40_000;
    while (!(await look())) {
        assert.ok(Date.now() < end, `waited in vain for ${what}`);
        await new Promise((r) => setTimeout(r, 50));
    }
}

describe(`The package, language server ${included ? 'included' : 'missing'}`, () => {
    let api: Api;
    let editor: vscode.TextEditor;
    const extension = vscode.extensions.getExtension<Api>('aaronmcgeo.scepter-lang')!;

    // Two steps with names: this once took longer than a minute, and nothing said which one.
    before('open the file', async () => {
        editor = await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(main));
    });
    before('activate the extension', async () => {
        api = await extension.activate();
    });

    it('colours the code', async () => {
        const tokens = await command<{ c: string; t: string }[]>(
            '_workbench.captureSyntaxTokens',
            main,
        );
        const scope = (text: string): string => tokens.find((t) => t.c.trim() === text)?.t ?? '';
        assert.match(scope('def'), /storage|keyword/);
        assert.match(scope('import'), /keyword/);
    });

    it('offers snippets', async () => {
        await editor.edit((e) => e.insert(new vscode.Position(editor.document.lineCount, 0), '\nmo'));
        const end = editor.document.positionAt(editor.document.getText().length);
        // VS Code reads the file with the snippets on its own; the language server may answer earlier.
        await until('the snippet for a model', async () => {
            const list = await command<vscode.CompletionList>(
                'vscode.executeCompletionItemProvider',
                main,
                end,
            );
            const snippets = list.items.filter((i) => i.kind === vscode.CompletionItemKind.Snippet);
            const names = snippets.map((i) => (typeof i.label === 'string' ? i.label : i.label.label));
            return names.includes('model');
        });
        await command('workbench.action.files.revert');
    });

    if (included) {
        it('starts its own server', async () => {
            await until('the server', () => api.isRunning());
            // `relative` knows that d: and D: are the same.
            const place = path.relative(extension.extensionPath, api.serverPath() ?? '');
            const system = `${process.platform}-${process.arch}`;
            assert.equal(path.dirname(place), path.join('server', system));
            assert.equal(api.timesMissing(), 0);
        });

        it('shows live errors, hover and definitions without a compiler', async () => {
            const text = editor.document.getText();
            const hover = await command<vscode.Hover[]>(
                'vscode.executeHoverProvider',
                main,
                editor.document.positionAt(text.indexOf('x = orb')),
            );
            const shown = hover.flatMap((h) => h.contents).map((c) => (typeof c === 'string' ? c : c.value));
            assert.match(shown.join(), /Tensor\[f32, 2, 4\]/);
            const found = await command<(vscode.Location | vscode.LocationLink)[]>(
                'vscode.executeDefinitionProvider',
                main,
                editor.document.positionAt(text.indexOf('length()')),
            );
            const target = found[0]!;
            const file = 'targetUri' in target ? target.targetUri : target.uri;
            assert.equal(path.basename(file.fsPath), 'geo.scep');
            const all = new vscode.Range(0, 0, editor.document.lineCount, 0);
            await editor.edit((e) => e.replace(all, 'def main():\n    total = 1\n    print(totl)\n'));
            // Not just any error: the one of `mo` above may still be there, the server waits before it checks.
            const codes = (): string => vscode.languages.getDiagnostics(main).map((d) => (typeof d.code === 'object' ? d.code.value : d.code)).join();
            await until('E0301 and nothing else', () => codes() === 'E0301');
            await command('workbench.action.files.revert');
        });
    } else {
        it('says once that there is no server, and goes on', async () => {
            assert.equal(api.isRunning(), false);
            assert.equal(api.serverPath(), undefined);
            assert.equal(api.timesMissing(), 1);
            await vscode.window.showTextDocument(main);
            assert.equal(api.timesMissing(), 1);
        });
    }
});
