// "Scepter: Register .scep File Icon in Windows": the icon in the Explorer, and "Open with VS Code".
// Only for the current user (HKEY_CURRENT_USER), so it needs no administrator. docs/editors.md says how to undo it.

import { execFile } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { promisify } from 'node:util';
import * as vscode from 'vscode';

const run = promisify(execFile);
const TYPE = 'Scepter.SourceFile';

/** A program of Windows itself, not one of the same name from the PATH. */
export function system(name: string): string {
    return path.join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32', name);
}

/** What is written: key, name of the value ('' is the default one), value. */
export function entries(classes: string, icon: string, editor: string): [string, string, string][] {
    const type = `${classes}\\${TYPE}`;
    return [
        [`${classes}\\.scep`, '', TYPE],
        [`${classes}\\.scep`, 'PerceivedType', 'text'],
        [type, '', 'Scepter source file'],
        [`${type}\\DefaultIcon`, '', icon],
        [`${type}\\shell\\open`, '', 'Open with VS Code'],
        [`${type}\\shell\\open\\command`, '', `"${editor}" "%1"`],
    ];
}

/** Write them. The icon is copied first: the folder of the extension changes with every version. */
export async function register(
    classes: string,
    icon: string,
    storage: string,
    editor: string,
): Promise<void> {
    fs.mkdirSync(storage, { recursive: true });
    const copy = path.join(storage, 'scep-file.ico');
    fs.copyFileSync(icon, copy);
    for (const [key, name, value] of entries(classes, copy, editor)) {
        const which = name === '' ? ['/ve'] : ['/v', name];
        await run(system('reg.exe'), ['add', key, ...which, '/t', 'REG_SZ', '/d', value, '/f']);
    }
}

export async function registerFileIcon(context: vscode.ExtensionContext): Promise<void> {
    if (process.platform !== 'win32') {
        void vscode.window.showInformationMessage('This is for Windows only.');
        return;
    }
    const yes = 'Register';
    const answer = await vscode.window.showInformationMessage(
        'Show the Scepter icon for .scep files in the Windows Explorer, and open them with VS Code?',
        { modal: true, detail: 'This changes the file types of your user account only.' },
        yes,
    );
    if (answer !== yes) {
        return;
    }
    try {
        const icon = path.join(context.extensionPath, 'images', 'scep-file.ico');
        const storage = context.globalStorageUri.fsPath;
        await register('HKCU\\Software\\Classes', icon, storage, process.execPath);
    } catch (error) {
        void vscode.window.showErrorMessage(`The icon was not registered: ${error}`);
        return;
    }
    // Ask the Explorer to read the icons again. Without it they appear after the next sign-in.
    await run(system('ie4uinit.exe'), ['-show']).catch(() => undefined);
    void vscode.window.showInformationMessage('.scep files now have the Scepter icon.');
}
