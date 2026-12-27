// The entry in the status bar: the version of the compiler and the back end. A click switches the back end.

import * as vscode from 'vscode';
import { find, version } from './tools';

export class Status {
    readonly item: vscode.StatusBarItem;
    private known: { path: string; version: string | undefined } | undefined;

    constructor(context: vscode.ExtensionContext) {
        this.item = vscode.window.createStatusBarItem(
            'scepter.status',
            vscode.StatusBarAlignment.Right,
            100,
        );
        this.item.name = 'Scepter';
        context.subscriptions.push(
            this.item,
            vscode.window.onDidChangeActiveTextEditor(() => this.update()),
            vscode.workspace.onDidChangeConfiguration((e) => {
                if (e.affectsConfiguration('scepter')) {
                    this.known = undefined;
                    void this.update();
                }
            }),
        );
        void this.update();
    }

    /** The compiler may be another one now. */
    forget(): void {
        this.known = undefined;
        void this.update();
    }

    async update(): Promise<void> {
        const document = vscode.window.activeTextEditor?.document;
        if (document?.languageId !== 'scepter') {
            this.item.hide();
            return;
        }
        const compiler = find('scepter');
        if (compiler === undefined) {
            this.item.text = '$(warning) Scepter';
            this.item.tooltip = 'The Scepter compiler is not installed. Click to change that.';
            this.item.command = 'scepter.showVersion';
            this.item.show();
            return;
        }
        if (this.known?.path !== compiler.path) {
            this.known = { path: compiler.path, version: await version(compiler.path) };
        }
        const settings = vscode.workspace.getConfiguration('scepter');
        const backend = settings.get<string>('backend', 'auto');
        const noGpu = settings.get<string>('device', 'auto') === 'cpu';
        const about = noGpu ? `${backend}, no GPU` : backend;
        this.item.text = `Scepter ${this.known.version ?? ''} (${about})`;
        this.item.tooltip = `${compiler.path}\nBack end: ${backend}. Click to change it.`;
        this.item.command = 'scepter.selectBackend';
        this.item.show();
    }
}
