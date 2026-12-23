// Running, building and checking a file, as tasks: the output goes to a terminal, and the problem matcher
// `$scepter` puts the errors into the Problems panel.

import * as path from 'node:path';
import * as vscode from 'vscode';
import { find } from './tools';

export interface ScepterTask extends vscode.TaskDefinition {
    type: 'scepter';
    command: 'run' | 'build' | 'check';
    file: string;
    release?: boolean;
    args?: string[];
}

/** What the setting `scepter.backend` adds to a command line. */
export function backendArgs(): string[] {
    const backend = vscode.workspace.getConfiguration('scepter').get<string>('backend', 'auto');
    return backend === 'auto' ? [] : ['--backend', backend];
}

/** What the setting `scepter.device` adds to the environment of a program. */
export function deviceEnv(): Record<string, string> {
    const device = vscode.workspace.getConfiguration('scepter').get<string>('device', 'auto');
    return device === 'cpu' ? { SCEPTER_GPU: 'off' } : {};
}

/** Where to run the compiler for a file: the folder that is open, or the folder of the file. */
export function folderOf(file: string): string {
    const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(file));
    return folder?.uri.fsPath ?? path.dirname(file);
}

/** The file as it is shown in messages: relative to the folder when it is inside. */
function shown(file: string, folder: string): string {
    const inside = path.relative(folder, file);
    return inside.startsWith('..') || path.isAbsolute(inside) ? file : inside;
}

export function commandLine(task: ScepterTask, file: string): string[] {
    const args: string[] = [task.command, file];
    if (task.command !== 'check') {
        args.push(...backendArgs());
        if (task.release === true) {
            args.push('--release');
        }
    }
    if (task.command === 'run' && task.args !== undefined && task.args.length > 0) {
        args.push('--', ...task.args);
    }
    return args;
}

/** The task for a definition, or undefined when there is no compiler. */
export function taskFor(
    definition: ScepterTask,
    scope: vscode.WorkspaceFolder | vscode.TaskScope = vscode.TaskScope.Workspace,
): vscode.Task | undefined {
    const compiler = find('scepter');
    if (compiler === undefined) {
        return undefined;
    }
    const isFolder = typeof scope === 'object';
    // `${file}` and the like in tasks.json are replaced by the editor, also in the arguments.
    const cwd = path.isAbsolute(definition.file)
        ? folderOf(definition.file)
        : isFolder
          ? scope.uri.fsPath
          : vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    const file = path.isAbsolute(definition.file)
        ? shown(definition.file, cwd ?? '')
        : definition.file;
    const mode = definition.release === true ? ' (release)' : '';
    const task = new vscode.Task(
        definition,
        scope,
        `${definition.command} ${path.basename(definition.file)}${mode}`,
        'scepter',
        new vscode.ProcessExecution(compiler.path, commandLine(definition, file), {
            cwd,
            env: deviceEnv(),
        }),
        '$scepter',
    );
    task.presentationOptions = { clear: true, panel: vscode.TaskPanelKind.Dedicated };
    if (definition.command === 'build') {
        task.group = vscode.TaskGroup.Build;
    }
    return task;
}

/** Offers run, build and check for the file in front, and completes the ones written in tasks.json. */
export const provider: vscode.TaskProvider = {
    provideTasks(): vscode.Task[] {
        const document = vscode.window.activeTextEditor?.document;
        if (document?.languageId !== 'scepter' || document.uri.scheme !== 'file') {
            return [];
        }
        const file = document.uri.fsPath;
        const definitions: ScepterTask[] = [
            { type: 'scepter', command: 'run', file },
            { type: 'scepter', command: 'run', file, release: true },
            { type: 'scepter', command: 'build', file },
            { type: 'scepter', command: 'build', file, release: true },
            { type: 'scepter', command: 'check', file },
        ];
        return definitions.flatMap((d) => taskFor(d) ?? []);
    },
    resolveTask(task: vscode.Task): vscode.Task | undefined {
        const definition = task.definition as ScepterTask;
        if (typeof definition.file !== 'string') {
            return undefined;
        }
        return taskFor(definition, task.scope as vscode.WorkspaceFolder | vscode.TaskScope);
    },
};
