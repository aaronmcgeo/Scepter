// Test the package for this system (`vsce package --target ...`) as it is after installing: every feature with
// the compiler, then what a user has without one, and last a system that it has no language server for.

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';

const { version } = JSON.parse(fs.readFileSync('package.json', 'utf8'));
const target = `${process.platform}-${process.arch}`;
const vsix = `scepter-lang-${target}-${version}.vsix`;
const own = fs.existsSync(`server/${target}`);
for (const mode of [[], ...(own ? [['included']] : []), ['missing']]) {
    const args = ['out/test/start.js', vsix, ...mode];
    if (spawnSync(process.execPath, args, { stdio: 'inherit' }).status !== 0) {
        process.exit(1);
    }
}
