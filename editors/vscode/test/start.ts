// Start a real VS Code with the extension and a small workspace, and run the tests in it.
//
//     node out/test/start.js                     the extension in this folder
//     node out/test/start.js some.vsix           the package, installed as a user would
//     node out/test/start.js some.vsix included  only what works without settings and a compiler
//     node out/test/start.js some.vsix missing   the same, after taking its language server away
//
// VSCODE_VERSION=1.105.0 tests an older version than the current one. TEST_GREP=word runs only some tests, and
// TEST_REPEAT=50 all of them so many times. After a failure the logs of VS Code are in out/failed-logs; TEST_LOG=trace
// makes them longer.

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
    downloadAndUnzipVSCode,
    resolveCliArgsFromVSCodeExecutablePath,
    runTests,
} from '@vscode/test-electron';

const GEO = `## A point in the plane.
struct Point:
    x: f64
    y: f64

    ## How far it is from the origin.
    def length(self) -> f64:
        return sqrt(self.x * self.x + self.y * self.y)
`;

const MAIN = `import orb
from geo import Point


def main():
    p = Point(3.0, 4.0)
    x = orb.ones(2, 3) @ orb.ones(3, 4)
    print(p.length(), x.size(1))
`;

async function main(): Promise<void> {
    const extension = path.resolve(__dirname, '../..');
    const repo = path.resolve(extension, '../..');
    const suffix = process.platform === 'win32' ? '.exe' : '';
    const tool = (name: string): string => {
        const built = ['release', 'debug'].map((p) => path.join(repo, 'target', p, name + suffix));
        const newest = built
            .filter((f) => fs.existsSync(f))
            .sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs)[0];
        if (newest === undefined) {
            throw new Error(`${name} is not built: cargo build -p scepter-driver -p scepter-lsp`);
        }
        return newest;
    };

    // The folder has a space in its name, like the one this was written in.
    const base = fs.mkdtempSync(path.join(os.tmpdir(), 'scepter vscode '));
    const folder = path.join(base, 'my programs');
    fs.mkdirSync(path.join(folder, '.vscode'), { recursive: true });
    fs.writeFileSync(path.join(folder, 'geo.scep'), GEO);
    fs.writeFileSync(path.join(folder, 'main.scep'), MAIN);
    fs.writeFileSync(path.join(folder, 'crash.scep'), 'def main():\n    print([1][5])\n');
    const bare = process.argv[3]; // `included` or `missing`
    const settings =
        bare !== undefined
            ? {}
            : {
                  'scepter.serverPath': tool('scepter-lsp'),
                  'scepter.compilerPath': tool('scepter'),
              };
    fs.writeFileSync(path.join(folder, '.vscode', 'settings.json'), JSON.stringify(settings));

    const program = await downloadAndUnzipVSCode(process.env['VSCODE_VERSION'] ?? 'stable');
    const vsix = process.argv[2] && path.resolve(process.argv[2]);
    const installed = path.join(base, 'extensions');
    const nothing = path.join(base, 'nothing'); // VS Code wants an extension that is being developed
    if (vsix !== undefined) {
        fs.mkdirSync(nothing);
        const empty = { name: 'nothing', publisher: 'test', version: '1.0.0', engines: { vscode: '*' } };
        fs.writeFileSync(path.join(nothing, 'package.json'), JSON.stringify(empty));
        const [cli, ...args] = resolveCliArgsFromVSCodeExecutablePath(program);
        const own = args.filter((a) => !a.startsWith('--extensions-dir') && !a.startsWith('--user-data'));
        const done = spawnSync(
            `"${cli}"`,
            [
                ...own.map((a) => `"${a}"`),
                `"--extensions-dir=${installed}"`,
                `"--user-data-dir=${path.join(base, 'user')}"`,
                '--install-extension',
                `"${vsix}"`,
            ],
            { stdio: 'inherit', shell: true },
        );
        if (done.status !== 0) {
            throw new Error('the package was not installed');
        }
        if (bare === 'missing') {
            for (const entry of fs.readdirSync(installed, { withFileTypes: true })) {
                if (entry.isDirectory()) {
                    const server = path.join(installed, entry.name, 'server');
                    fs.rmSync(server, { recursive: true, force: true });
                }
            }
        }
    }
    try {
        const code = await runTests({
            vscodeExecutablePath: program,
            extensionDevelopmentPath: vsix === undefined ? extension : nothing,
            extensionTestsPath: path.join(__dirname, 'suite', 'index.js'),
            extensionTestsEnv: bare === undefined ? {} : { SCEPTER_TEST_SERVER: bare },
            launchArgs: [
                folder,
                ...(vsix === undefined ? ['--disable-extensions'] : [`--extensions-dir=${installed}`]),
                '--disable-workspace-trust',
                '--disable-gpu',
                `--log=${process.env['TEST_LOG'] ?? 'info'}`,
                `--user-data-dir=${path.join(base, 'user')}`,
            ],
        });
        process.exitCode = code;
    } catch (error) {
        // What VS Code itself wrote says more than a test that waited in vain.
        const kept = path.join(extension, 'out', 'failed-logs');
        try {
            fs.rmSync(kept, { recursive: true, force: true });
            fs.cpSync(path.join(base, 'user', 'logs'), kept, { recursive: true });
            console.error(`the logs of VS Code are in ${kept}`);
        } catch (none) {
            console.error(`VS Code left no logs: ${none}`);
        }
        throw error;
    } finally {
        try {
            fs.rmSync(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
        } catch (error) {
            // On Windows a process of VS Code may still hold a file. That says nothing about the tests.
            console.warn(`${base} is left behind: ${error}`);
        }
    }
}

main().catch((error: unknown) => {
    console.error(error);
    process.exitCode = 1;
});
