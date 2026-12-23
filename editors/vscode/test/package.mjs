// Test the package for this system (`vsce package --target ...`) as it is after installing: every feature with
// the compiler, then what a user has without one, and last a system that it has no language server for.
//
//     node test/package.mjs [bare]     bare: without the part that needs the compiler

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';

const { name, version } = JSON.parse(fs.readFileSync('package.json', 'utf8'));
const vsix = `${name}-${process.platform}-${process.arch}-${version}.vsix`;
const modes = [['included'], ['missing']];
if (process.argv[2] !== 'bare') {
    modes.unshift([]);
}
for (const mode of modes) {
    const args = ['out/test/start.js', vsix, ...mode];
    if (spawnSync(process.execPath, args, { stdio: 'inherit' }).status !== 0) {
        process.exit(1);
    }
}
