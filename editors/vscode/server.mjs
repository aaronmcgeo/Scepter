// Build the language server for the system this runs on, into server/<system>/ (npm run server). Everything else
// in server/ is removed: a package must not contain a server for another system.

import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';

const system = `${process.platform}-${process.arch}`;
const repo = path.resolve(import.meta.dirname, '../..');
const host = /^host: (.*)$/m.exec(execFileSync('rustc', ['-vV'], { encoding: 'utf8' }))[1];

// Linux: musl, a program without any shared library, so that the version of the C library does not matter.
const targets = {
    'win32-x64': host.includes('windows') ? host : 'x86_64-pc-windows-msvc',
    'linux-x64': 'x86_64-unknown-linux-musl',
    'linux-arm64': 'aarch64-unknown-linux-musl',
    'darwin-x64': 'x86_64-apple-darwin',
    'darwin-arm64': 'aarch64-apple-darwin',
};
const target = targets[system];
if (target === undefined) {
    throw new Error(`no language server is built for ${system}`);
}
if (target !== host) {
    execFileSync('rustup', ['target', 'add', target], { stdio: 'inherit' });
}
const env = { ...process.env };
if (target.endsWith('-msvc')) {
    env.RUSTFLAGS = `${env.RUSTFLAGS ?? ''} -C target-feature=+crt-static`.trim(); // no vcruntime140.dll
}
const args = ['build', '--release', '--locked', '-p', 'scepter-lsp', '--target', target];
execFileSync('cargo', args, { cwd: repo, env, stdio: 'inherit' });

const name = process.platform === 'win32' ? 'scepter-lsp.exe' : 'scepter-lsp';
const folder = path.join(import.meta.dirname, 'server');
const file = path.join(folder, system, name);
fs.rmSync(folder, { recursive: true, force: true });
fs.mkdirSync(path.dirname(file), { recursive: true });
fs.copyFileSync(path.join(repo, 'target', target, 'release', name), file);
fs.chmodSync(file, 0o755);
const version = execFileSync(file, ['--version'], { encoding: 'utf8' }).trim();
console.log(`${version} for ${system} (${target}): ${fs.statSync(file).size} bytes`);
