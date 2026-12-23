// A stand-in for the module `vscode`, for tests of code that asks it only a few questions.

export const state = {
    settings: {} as Record<string, unknown>,
    folders: [] as string[],
    trusted: true,
};

export const workspace = {
    get isTrusted(): boolean {
        return state.trusted;
    },
    get workspaceFolders(): { uri: { fsPath: string; scheme: string } }[] {
        return state.folders.map((f) => ({ uri: { fsPath: f, scheme: 'file' } }));
    },
    getConfiguration: () => ({
        get: (name: string, otherwise: unknown) => state.settings[name] ?? otherwise,
    }),
    getWorkspaceFolder: () => undefined,
};

export const Uri = { parse: (text: string) => text, file: (text: string) => text };
export const window = {};
export const commands = {};
export const env = {};
export class Task {}
export class ProcessExecution {}
export const TaskScope = { Workspace: 2 };
export const TaskGroup = {};
export const TaskPanelKind = {};
