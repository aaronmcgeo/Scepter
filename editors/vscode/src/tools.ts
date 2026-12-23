// Where the compiler and the language server are.

import { execFile } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import * as vscode from 'vscode';

export type Tool = 'scepter' | 'scepter-lsp';

export interface Found {
    path: string;
    /** `folder`: built from the source in the open folder. `extension`: came with the extension. */
    from: 'setting' | 'folder' | 'extension' | 'path';
}

const SETTING: Record<Tool, string> = { scepter: 'compilerPath', 'scepter-lsp': 'serverPath' };

function isFile(file: string): boolean {
    try {
        return fs.statSync(file).isFile();
    } catch {
        return false;
    }
}

function executable(name: string): string {
    return process.platform === 'win32' ? `${name}.exe` : name;
}

/** The system this runs on, as the Marketplace names it: `win32-x64`, `linux-arm64` ... */
export const PLATFORM = `${process.platform}-${process.arch}`;

let home: string | undefined;

/** Where the extension is installed. */
export function installedIn(folder: string): void {
    home = folder;
}

/** The language server that came with the extension, if there is one for this system. */
function included(tool: Tool): string | undefined {
    if (home === undefined || tool !== 'scepter-lsp') {
        return undefined;
    }
    const file = path.join(home, 'server', PLATFORM, executable(tool));
    return isFile(file) ? file : undefined;
}

/** The setting for a tool as a full path, or undefined when it is empty. */
export function configured(tool: Tool): string | undefined {
    const value = vscode.workspace.getConfiguration('scepter').get<string>(SETTING[tool], '').trim();
    if (value === '') {
        return undefined;
    }
    const full = value.replace(/^~(?=[\\/])/, os.homedir());
    const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ?? '';
    return path.resolve(folder, full.replace('${workspaceFolder}', folder));
}

/**
 * Look for a tool: the setting, a build in an open folder, the extension itself, the PATH. A program from
 * the folder is only used when the user trusts the folder. A setting that points to nothing is not papered over.
 */
export function find(tool: Tool): Found | undefined {
    const wanted = configured(tool);
    if (wanted !== undefined) {
        return isFile(wanted) ? { path: wanted, from: 'setting' } : undefined;
    }
    if (vscode.workspace.isTrusted) {
        for (const folder of vscode.workspace.workspaceFolders ?? []) {
            for (const profile of ['release', 'debug']) {
                const built = path.join(folder.uri.fsPath, 'target', profile, executable(tool));
                if (folder.uri.scheme === 'file' && isFile(built)) {
                    return { path: built, from: 'folder' };
                }
            }
        }
    }
    const own = included(tool);
    if (own !== undefined) {
        return { path: own, from: 'extension' };
    }
    for (const dir of (process.env['PATH'] ?? '').split(path.delimiter)) {
        // An empty or relative entry would mean the current folder.
        const file = path.join(dir, executable(tool));
        if (path.isAbsolute(dir) && isFile(file)) {
            return { path: file, from: 'path' };
        }
    }
    return undefined;
}

/** Why a tool was not found, for the user. */
export function whyMissing(tool: Tool): string {
    const wanted = configured(tool);
    if (wanted !== undefined) {
        return `The setting scepter.${SETTING[tool]} points to ${wanted}, and there is no such file.`;
    }
    return tool === 'scepter'
        ? 'The Scepter compiler was not found.'
        : `Scepter: highlighting and snippets work, but this package has no language server for ${PLATFORM}. ` +
              'Install it to get errors, hover and completion.';
}

export const INSTALL = vscode.Uri.parse(
    'https://github.com/aaronmcgeo/Scepter/blob/main/docs/editors.md#install-the-compiler-and-the-server',
);

/** Say that a tool is missing, with the ways out. */
export async function reportMissing(tool: Tool): Promise<void> {
    const how = 'How to install';
    const settings = 'Open settings';
    const answer = await vscode.window.showErrorMessage(whyMissing(tool), how, settings);
    if (answer === how) {
        await vscode.env.openExternal(INSTALL);
    } else if (answer === settings) {
        await vscode.commands.executeCommand('workbench.action.openSettings', 'scepter');
    }
}

export interface Output {
    code: number;
    stdout: string;
    stderr: string;
}

/** Run a tool and collect what it prints. */
export function output(file: string, args: string[], cwd?: string): Promise<Output> {
    return new Promise((resolve) => {
        const options = { cwd, maxBuffer: 256 * 1024 * 1024, windowsHide: true };
        execFile(file, args, options, (error, stdout, stderr) => {
            const code = error === null ? 0 : typeof error.code === 'number' ? error.code : 1;
            resolve({ code, stdout, stderr: stderr !== '' ? stderr : (error?.message ?? '') });
        });
    });
}

/** `0.4.0` from `scepter 0.4.0`. */
export async function version(file: string): Promise<string | undefined> {
    const { code, stdout } = await output(file, ['--version']);
    return code === 0 ? stdout.trim().split(' ').pop() : undefined;
}

/**
 * Windows locks a program while it runs, so a server from `target` would keep `cargo build` from replacing
 * it. Run a copy of it instead, and remove the copies from before.
 */
export function copyForRunning(file: string, storage: string): string {
    try {
        fs.mkdirSync(storage, { recursive: true });
        const stamp = Math.round(fs.statSync(file).mtimeMs);
        const copy = path.join(storage, executable(`scepter-lsp-${stamp}`));
        for (const old of fs.readdirSync(storage)) {
            if (old.startsWith('scepter-lsp-') && path.join(storage, old) !== copy) {
                fs.rmSync(path.join(storage, old), { force: true, maxRetries: 0 });
            }
        }
        if (!isFile(copy)) {
            fs.copyFileSync(file, copy);
        }
        return copy;
    } catch {
        return file; // for example an old copy that still runs in another window
    }
}
