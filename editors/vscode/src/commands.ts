// The commands of the palette and of the buttons above the editor.

import * as path from 'node:path';
import * as vscode from 'vscode';
import { registerFileIcon } from './explorer';
import { type ScepterTask, backendArgs, folderOf, taskFor } from './tasks';
import { find, output, reportMissing, version } from './tools';

/** The file in front, saved: the compiler reads it from the disk. */
async function currentFile(): Promise<string | undefined> {
    let document = vscode.window.activeTextEditor?.document;
    if (document?.languageId !== 'scepter') {
        void vscode.window.showInformationMessage('Open a Scepter file (.scep) first.');
        return undefined;
    }
    if (document.isDirty || document.isUntitled) {
        const saved = await document.save();
        if (!saved) {
            return undefined; // the user closed the dialog
        }
        document = vscode.window.activeTextEditor?.document; // a new file has got its name now
    }
    return document?.uri.scheme === 'file' ? document.uri.fsPath : undefined;
}

async function start(command: ScepterTask['command'], release = false): Promise<void> {
    const file = await currentFile();
    if (file === undefined) {
        return;
    }
    // The modules it imports are read from the disk as well.
    await vscode.workspace.saveAll(false);
    const task = taskFor({ type: 'scepter', command, file, release });
    if (task === undefined) {
        await reportMissing('scepter');
        return;
    }
    await vscode.tasks.executeTask(task);
}

async function build(): Promise<void> {
    const debug = { label: 'Debug', description: 'quick to build, with every check' };
    const release = { label: 'Release', description: 'optimized' };
    const choice = await vscode.window.showQuickPick([debug, release], {
        placeHolder: 'Build an executable next to the open folder',
    });
    if (choice !== undefined) {
        await start('build', choice === release);
    }
}

// ---- generated code ----

/** Shows text that the compiler made, in an editor that cannot be changed. */
export class Generated implements vscode.TextDocumentContentProvider {
    static readonly scheme = 'scepter-generated';
    private readonly texts = new Map<string, string>();
    private readonly changed = new vscode.EventEmitter<vscode.Uri>();
    readonly onDidChange = this.changed.event;

    provideTextDocumentContent(uri: vscode.Uri): string {
        return this.texts.get(uri.toString()) ?? '';
    }

    async show(name: string, language: string, text: string): Promise<void> {
        const uri = vscode.Uri.from({ scheme: Generated.scheme, path: `/${name}` });
        this.texts.set(uri.toString(), text);
        this.changed.fire(uri);
        const document = await vscode.workspace.openTextDocument(uri);
        const known = await vscode.languages.getLanguages();
        if (known.includes(language)) {
            await vscode.languages.setTextDocumentLanguage(document, language);
        }
        await vscode.window.showTextDocument(document, {
            viewColumn: vscode.ViewColumn.Beside,
            preserveFocus: true,
            preview: true,
        });
    }
}

/** Run the compiler on the file and show what it prints. */
async function show(
    generated: Generated,
    args: string[],
    suffix: string,
    language: string,
): Promise<void> {
    const file = await currentFile();
    if (file === undefined) {
        return;
    }
    const compiler = find('scepter');
    if (compiler === undefined) {
        await reportMissing('scepter');
        return;
    }
    const { code, stdout, stderr } = await output(compiler.path, [...args, file], folderOf(file));
    if (code !== 0) {
        const first = stderr.trim().split('\n')[0] ?? '';
        // Not awaited: the command is done, however long the message stays.
        void vscode.window.showErrorMessage(first, 'Show problems').then((answer) => {
            if (answer !== undefined) {
                void vscode.commands.executeCommand('workbench.actions.view.problems');
            }
        });
        return;
    }
    // The report goes to stderr, code to stdout.
    const text = stdout.trim() === 'ok' || stdout.trim() === '' ? stderr : stdout;
    await generated.show(path.basename(file, '.scep') + suffix, language, text);
}

// ---- the rest ----

async function selectBackend(): Promise<void> {
    const choices = [
        { label: 'auto', description: 'LLVM when the C compiler is clang, else C' },
        { label: 'llvm', description: 'LLVM IR (needs clang)' },
        { label: 'c', description: 'C (clang, gcc or zig)' },
    ];
    const choice = await vscode.window.showQuickPick(choices, {
        placeHolder: 'The code generator for running and building',
    });
    if (choice !== undefined) {
        const settings = vscode.workspace.getConfiguration('scepter');
        const folder = vscode.workspace.workspaceFolders !== undefined;
        const target = folder
            ? vscode.ConfigurationTarget.Workspace
            : vscode.ConfigurationTarget.Global;
        await settings.update('backend', choice.label, target);
    }
}

export async function showVersion(): Promise<void> {
    const lines: string[] = [];
    for (const tool of ['scepter', 'scepter-lsp'] as const) {
        const found = find(tool);
        const number = found && (await version(found.path));
        if (found === undefined || number === undefined) {
            await reportMissing(tool);
            return;
        }
        lines.push(`${tool} ${number} (${found.path})`);
    }
    await vscode.commands.executeCommand('setContext', 'scepter.found', true);
    void vscode.window.showInformationMessage(lines.join('  •  '));
}

const EXAMPLE = `# Save this file (example.scep), then press the play button above.

struct Point:
    x: f64
    y: f64

    ## How far it is from the origin. Hover over a call to read this.
    def length(self) -> f64:
        return sqrt(self.x * self.x + self.y * self.y)


def main():
    points = [Point(3.0, 4.0), Point(x=1.0, y=1.0)]
    for p in points:
        print(p, p.length())
`;

async function openExample(): Promise<void> {
    const document = await vscode.workspace.openTextDocument({
        language: 'scepter',
        content: EXAMPLE,
    });
    await vscode.window.showTextDocument(document);
}

export function register(context: vscode.ExtensionContext): void {
    const generated = new Generated();
    const add = (name: string, run: () => unknown): void => {
        context.subscriptions.push(vscode.commands.registerCommand(`scepter.${name}`, run));
    };
    context.subscriptions.push(
        vscode.workspace.registerTextDocumentContentProvider(Generated.scheme, generated),
    );
    add('run', () => start('run'));
    add('check', () => start('check'));
    add('build', build);
    add('showVizierReport', () =>
        show(generated, ['check', '--vizier-report'], ' (Vizier report).txt', 'plaintext'),
    );
    add('emitC', () => show(generated, ['emit-c', ...backendArgs()], '.c', 'c'));
    add('emitLlvm', () => show(generated, ['emit-llvm'], '.ll', 'llvm'));
    add('format', () => vscode.commands.executeCommand('editor.action.formatDocument'));
    add('selectBackend', selectBackend);
    add('showVersion', showVersion);
    add('openExample', openExample);
    add('registerFileIcon', () => registerFileIcon(context));
}
