// Getting the compiler: download it, keep it at the version of the extension, and say when there is a newer release. The work is
// done by the same scripts that a user runs in a terminal (install/ in the repository), and they come with the extension.

import { type ChildProcess, type ChildProcessByStdio, spawn } from 'node:child_process';
import * as path from 'node:path';
import type { Readable } from 'node:stream';
import * as vscode from 'vscode';
import { type Found, NEVER, configured, find, installFolder, installed, reportMissing, version } from './tools';

const NEWEST = 'https://api.github.com/repos/aaronmcgeo/Scepter/releases/latest';
const DAY = 24 * 60 * 60 * 1000;

/** `[0, 6, 0]` from `v0.6.0-rc.1`; undefined when it is no version. */
export function numbers(text: string): [number, number, number] | undefined {
    const found = /^v?(\d+)\.(\d+)\.(\d+)/.exec(text.trim());
    return found === null ? undefined : [Number(found[1]), Number(found[2]), Number(found[3])];
}

/** Below 0: a is older. Parts that are no versions are equal to everything. */
export function compare(a: string, b: string): number {
    const [x, y] = [numbers(a), numbers(b)];
    if (x === undefined || y === undefined) {
        return 0;
    }
    // A version for trying (0.6.0-rc.1) comes before the one without the addition.
    return x[0] - y[0] || x[1] - y[1] || x[2] - y[2] || Number(b.includes('-')) - Number(a.includes('-'));
}

/** Do a compiler and an extension belong together? The last number is for corrections of one of the two. */
export function matches(compiler: string, extension: string): boolean {
    const [x, y] = [numbers(compiler), numbers(extension)];
    return x === undefined || y === undefined || (x[0] === y[0] && x[1] === y[1]);
}

/** The program and its arguments that install the newest release. */
export function installer(scripts: string): { file: string; args: string[] } {
    if (process.platform === 'win32') {
        const script = path.join(scripts, 'install.ps1');
        return {
            file: path.join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32/WindowsPowerShell/v1.0/powershell.exe'),
            args: ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script],
        };
    }
    return { file: '/bin/sh', args: [path.join(scripts, 'install.sh')] };
}

/** Start it so that it can be stopped with everything that it has started. */
export function start(file: string, args: string[]): ChildProcessByStdio<null, Readable, Readable> {
    // An editor that was started from PowerShell 7 has its modules in this variable, and the PowerShell of Windows cannot load them.
    const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toLowerCase() !== 'psmodulepath'));
    const detached = process.platform !== 'win32';
    return spawn(file, args, { env, detached, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
}

/** Otherwise the download goes on after its script has been stopped. */
export function stop(child: ChildProcess): void {
    if (child.pid === undefined) {
        return;
    }
    if (process.platform === 'win32') {
        const taskkill = path.join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32/taskkill.exe');
        spawn(taskkill, ['/PID', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' }).on('error', () => child.kill());
        return;
    }
    try {
        process.kill(-child.pid, 'SIGTERM');
    } catch {
        // It has ended meanwhile.
    }
}

export class Installer {
    private busy: Promise<boolean> | undefined;

    constructor(
        private readonly context: vscode.ExtensionContext,
        private readonly log: vscode.LogOutputChannel,
        /** The compiler is another one now. */
        private readonly changed: () => Promise<void>,
    ) {
        context.subscriptions.push(
            vscode.commands.registerCommand('scepter.install', () => this.install()),
            vscode.commands.registerCommand('scepter.locate', () => this.locate()),
        );
    }

    private get own(): string {
        return String(this.context.extension.packageJSON.version);
    }

    /** Download and install, with a progress in the corner. True when there is a compiler afterwards. */
    install(): Promise<boolean> {
        this.busy ??= this.run().finally(() => (this.busy = undefined));
        return this.busy;
    }

    private async run(): Promise<boolean> {
        if (!vscode.workspace.isTrusted) {
            // Nothing from the folder takes part in this, so it is fine there too.
            this.log.info('installing in a restricted window');
        }
        const { file, args } = installer(path.join(this.context.extensionPath, 'install'));
        this.log.info(`${file} ${args.join(' ')}`);
        let last = '';
        let cancelled = false;
        const code = await vscode.window.withProgress(
            {
                location: vscode.ProgressLocation.Notification,
                title: 'Installing Scepter',
                cancellable: true,
            },
            (progress, cancel) =>
                new Promise<number>((resolve) => {
                    const child = start(file, args);
                    const say = (data: Buffer): void => {
                        for (const line of data.toString('utf8').split(/[\r\n]+/)) {
                            // The bar of a download is for a terminal.
                            if (line.trim() !== '' && !/^[#\s\d.%=O-]+$/.test(line)) {
                                this.log.info(line);
                                last = line.trim();
                                progress.report({ message: last.slice(0, 100) });
                            }
                        }
                    };
                    child.stdout.on('data', say);
                    child.stderr.on('data', say);
                    child.on('error', (error) => {
                        last = error.message;
                        resolve(1);
                    });
                    child.on('close', (n) => resolve(n ?? 1));
                    cancel.onCancellationRequested(() => {
                        cancelled = true;
                        stop(child);
                    });
                }),
        );
        if (cancelled) {
            this.log.info('cancelled');
            return false;
        }
        const compiler = installed('scepter');
        if (code !== 0 || compiler === undefined) {
            const show = 'Show the log';
            void vscode.window
                .showErrorMessage(`Scepter was not installed: ${last}`, show)
                .then((answer) => answer === show && this.log.show());
            return false;
        }
        // Otherwise the old one that somebody has located would still be used, and offered an update, for ever.
        const other = configured('scepter');
        let more = '';
        if (other !== undefined && other !== compiler) {
            const settings = vscode.workspace.getConfiguration('scepter');
            await settings.update('compilerPath', undefined, vscode.ConfigurationTarget.Global);
            more = configured('scepter') === undefined
                ? ` It is used now, and no longer ${other}.`
                : ' But this folder has a setting scepter.compilerPath with another one.';
        }
        await this.changed();
        void vscode.window.showInformationMessage(
            `Scepter ${(await version(compiler)) ?? ''} is installed.${more} Open a .scep file and press the play button.`,
        );
        return true;
    }

    /** Somebody has a compiler already. */
    async locate(): Promise<void> {
        const chosen = await vscode.window.showOpenDialog({
            title: 'Where is the Scepter compiler?',
            openLabel: 'Use this one',
            ...(process.platform === 'win32' ? { filters: { Programs: ['exe'] } } : {}),
        });
        const file = chosen?.[0]?.fsPath;
        if (file === undefined) {
            return;
        }
        if ((await version(file)) === undefined) {
            void vscode.window.showErrorMessage(`${file} is not the Scepter compiler.`);
            return;
        }
        const settings = vscode.workspace.getConfiguration('scepter');
        await settings.update('compilerPath', file, vscode.ConfigurationTarget.Global);
        await this.changed();
    }

    /** Did somebody say "Don't ask again" about this? */
    private isQuiet(about: string): boolean {
        return this.context.globalState.get<string[]>('quiet', []).includes(about);
    }

    private async silence(about: string): Promise<void> {
        const all = this.context.globalState.get<string[]>('quiet', []);
        await this.context.globalState.update('quiet', [...all.filter((x) => x !== about), about]);
    }

    /** After the start: offer a compiler when there is none, or one that fits, or a newer one. At most one message. */
    async look(): Promise<void> {
        const compiler = find('scepter');
        if (compiler === undefined) {
            if (!this.isQuiet('missing')) {
                await reportMissing('scepter', () => this.silence('missing'));
            }
            return;
        }
        const has = await version(compiler.path);
        if (has === undefined || compiler.from === 'folder') {
            return; // somebody works on the compiler itself
        }
        if (!matches(has, this.own)) {
            await this.offer(has);
            return;
        }
        await this.newer(compiler, has);
    }

    /** The versions of the compiler and of the extension do not fit. */
    private async offer(has: string): Promise<void> {
        const pair = `${has} and ${this.own}`;
        if (this.isQuiet(pair)) {
            return;
        }
        if (compare(has, this.own) > 0) {
            const update = 'Update the extension';
            const text = `The Scepter compiler has version ${has}, and this extension ${this.own}.`;
            const answer = await vscode.window.showWarningMessage(text, update, NEVER);
            if (answer === NEVER) {
                await this.silence(pair);
            } else if (answer === update) {
                await vscode.commands.executeCommand('workbench.extensions.action.checkForUpdates');
                await vscode.commands.executeCommand('extension.open', this.context.extension.id);
            }
            return;
        }
        // The newest one, whatever its last number is: there may be no compiler with exactly the version of the extension.
        const update = 'Update the compiler';
        const text = `The Scepter compiler has version ${has}, and this extension ${this.own}. Some things may not work.`;
        const answer = await vscode.window.showWarningMessage(text, update, NEVER);
        if (answer === NEVER) {
            await this.silence(pair);
        } else if (answer === update) {
            await this.install();
        }
    }

    /** Is there a newer release? Asked at most once a day, only for a compiler that was installed like this, and quietly. */
    private async newer(compiler: Found, has: string): Promise<void> {
        const settings = vscode.workspace.getConfiguration('scepter');
        const last = this.context.globalState.get<number>('lookedForUpdates', 0);
        const ours = path.dirname(compiler.path) === installFolder();
        if (!settings.get('checkForUpdates', true) || !ours || Date.now() - last < DAY) {
            return;
        }
        await this.context.globalState.update('lookedForUpdates', Date.now());
        let newest: string;
        try {
            const answer = await fetch(NEWEST, { signal: AbortSignal.timeout(10_000) });
            newest = String(((await answer.json()) as { tag_name?: unknown }).tag_name);
        } catch (error) {
            this.log.info(`no answer about newer releases: ${error}`);
            return;
        }
        if (compare(has, newest) >= 0) {
            return;
        }
        const [update, never] = ['Update', "Don't tell me again"];
        const answer = await vscode.window.showInformationMessage(
            `Scepter ${newest.replace(/^v/, '')} is there. You have ${has}.`,
            update,
            never,
        );
        if (answer === update) {
            await this.install();
        } else if (answer === never) {
            await settings.update('checkForUpdates', false, vscode.ConfigurationTarget.Global);
        }
    }
}
