// The Scepter extension. Everything that needs to understand a program is done by the language server
// (docs/lsp.md in the repository); this side starts it and adds the commands around the compiler.

import * as vscode from 'vscode';
import { LanguageClient, State } from 'vscode-languageclient/node';
import { register } from './commands';
import { Installer } from './install';
import { Status } from './status';
import { provider } from './tasks';
import { copyForRunning, find, installedIn, reportMissing } from './tools';

/** What the tests can look at. */
export interface Api {
    /** The server is there and has said hello. */
    isRunning(): boolean;
    serverPath(): string | undefined;
    status: vscode.StatusBarItem;
    /** How often the user was told that there is no language server. */
    timesMissing(): number;
}

let client: LanguageClient | undefined;
let running: string | undefined;
let missing = 0;

async function stop(): Promise<void> {
    const old = client;
    client = undefined;
    running = undefined;
    try {
        await old?.stop();
    } catch {
        // It had crashed or never started: there is nothing left to stop.
    }
    await old?.dispose().catch(() => undefined);
}

async function start(
    context: vscode.ExtensionContext,
    log: vscode.LogOutputChannel,
    asked: boolean,
): Promise<void> {
    const server = find('scepter-lsp');
    if (server === undefined) {
        // Once is enough, unless the user asks for the server.
        if (missing === 0 || asked) {
            missing++;
            void reportMissing('scepter-lsp');
        }
        return;
    }
    const command =
        server.from === 'folder'
            ? copyForRunning(server.path, context.globalStorageUri.fsPath)
            : server.path;
    log.info(`language server: ${server.path}`);
    const settings = vscode.workspace.getConfiguration('scepter');
    client = new LanguageClient(
        'scepter',
        'Scepter',
        { command },
        {
            documentSelector: [
                { language: 'scepter', scheme: 'file' },
                { language: 'scepter', scheme: 'untitled' },
            ],
            initializationOptions: { inlayHints: settings.get('inlayHints') },
            synchronize: { configurationSection: 'scepter' },
            outputChannel: log,
        },
    );
    running = server.path;
    try {
        await client.start();
    } catch (error) {
        running = undefined;
        void vscode.window.showErrorMessage(`The Scepter language server did not start: ${error}`);
    }
}

export async function activate(context: vscode.ExtensionContext): Promise<Api> {
    const log = vscode.window.createOutputChannel('Scepter', { log: true });
    context.subscriptions.push(log);
    installedIn(context.extensionPath);
    register(context);
    const status = new Status(context);

    // One start or stop at a time, in the order in which they were asked for.
    let last: Promise<void> = Promise.resolve();
    const restart = (asked = false): Promise<void> => {
        last = last.then(stop).then(() => start(context, log, asked));
        return last;
    };
    const installer = new Installer(context, log, async () => {
        status.forget();
        await restart();
    });
    context.subscriptions.push(
        vscode.tasks.registerTaskProvider('scepter', provider),
        vscode.commands.registerCommand('scepter.restartServer', () => restart(true)),
        vscode.workspace.onDidGrantWorkspaceTrust(() => restart()),
        vscode.workspace.onDidChangeConfiguration((e) => {
            if (e.affectsConfiguration('scepter.serverPath')) {
                void restart();
            }
        }),
    );
    await restart();
    // Not awaited: the editor is ready, whatever the user answers. Tests look at their own windows.
    if (context.extensionMode === vscode.ExtensionMode.Production && missing === 0) {
        void installer.look();
    }
    return {
        isRunning: () => client?.state === State.Running,
        serverPath: () => running,
        status: status.item,
        timesMissing: () => missing,
    };
}

export async function deactivate(): Promise<void> {
    await stop();
}
