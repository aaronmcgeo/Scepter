// A stand-in for the module `vscode`, for tests of code that asks it only a few questions.

export const state = {
    settings: {} as Record<string, unknown>,
    folders: [] as string[],
    trusted: true,
    /** What the user was told, and what they answer: one of the buttons, or nothing. */
    shown: [] as { text: string; buttons: string[] }[],
    answer: undefined as string | undefined,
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
        update: async (name: string, value: unknown) => {
            state.settings[name] = value;
        },
    }),
    getWorkspaceFolder: () => undefined,
};

export const Uri = { parse: (text: string) => text, file: (text: string) => text };
const show = async (text: string, ...buttons: string[]): Promise<string | undefined> => {
    state.shown.push({ text, buttons });
    return buttons.find((b) => b === state.answer);
};
type Work = (progress: { report: () => void }, cancel: { onCancellationRequested: () => void }) => Promise<unknown>;
export const window = {
    showInformationMessage: show,
    showWarningMessage: show,
    showErrorMessage: show,
    withProgress: (_: unknown, work: Work) => work({ report: () => undefined }, { onCancellationRequested: () => undefined }),
};
export const commands = {
    registerCommand: () => ({ dispose: () => undefined }),
    executeCommand: async () => undefined,
};
export const env = {};
export class Task {}
export class ProcessExecution {}
export const TaskScope = { Workspace: 2 };
export const TaskGroup = {};
export const TaskPanelKind = {};
export const ProgressLocation = { Notification: 15 };
export const ConfigurationTarget = { Global: 1 };
