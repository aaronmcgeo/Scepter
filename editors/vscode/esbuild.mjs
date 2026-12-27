// Bundle the extension into one file, and (not for the package) its tests.
//
//     node esbuild.mjs [--production]

import * as fs from 'node:fs';
import * as path from 'node:path';
import { build } from 'esbuild';

const production = process.argv.includes('--production');
const common = {
    bundle: true,
    platform: 'node',
    target: 'node20',
    format: 'cjs',
    logLevel: 'warning',
};

const { metafile } = await build({
    ...common,
    entryPoints: ['src/extension.ts'],
    outfile: 'dist/extension.js',
    external: ['vscode'],
    metafile: true,
    minify: production,
    sourcemap: !production,
    legalComments: 'none', // the licenses are in THIRD_PARTY_NOTICES.md
});

/** The license texts of every package that is in the bundle. */
function notices(inputs) {
    const folder = /^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\//;
    const packages = new Set(inputs.flatMap((file) => folder.exec(file)?.[1] ?? []));
    const parts = [...packages].map((dir) => {
        const about = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
        const file = fs.readdirSync(dir).find((name) => /^licen[sc]e/i.test(name));
        if (file === undefined) {
            throw new Error(`${dir} has no license file`);
        }
        const text = fs.readFileSync(path.join(dir, file), 'utf8').replaceAll('\r\n', '\n').trim();
        const title = `## ${about.name} ${about.version} (${about.license})`;
        return `${title}\n\n\`\`\`text\n${text}\n\`\`\`\n`;
    });
    // The crates in the language server: written by cargo-about (npm run licenses).
    // The standard library is not a crate for it, so that note is written by hand.
    const rust = ['licenses/rust.md', 'licenses/std.md']
        .map((file) => fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n').trim() + '\n')
        .join('\n');
    const head = 'The extension contains the following packages, bundled into `dist/extension.js`.';
    return `# Third-party notices\n\n${head}\n\n${parts.sort().join('\n')}\n${rust}`;
}

if (production) {
    fs.writeFileSync('THIRD_PARTY_NOTICES.md', notices(Object.keys(metafile.inputs)));
    fs.copyFileSync('../../LICENSE', 'LICENSE');
    // The same scripts that a user runs in a terminal.
    fs.mkdirSync('install', { recursive: true });
    for (const script of ['install.ps1', 'install.sh']) {
        fs.copyFileSync(`../../install/${script}`, `install/${script}`);
    }
} else {
    await build({
        ...common,
        entryPoints: [
            'test/start.ts',
            'test/suite/index.ts',
            'test/suite/extension.test.ts',
            'test/suite/package.test.ts',
        ],
        outdir: 'out/test',
        external: ['vscode', 'mocha', '@vscode/test-electron'],
        sourcemap: 'inline',
    });
    await build({
        ...common,
        entryPoints: ['test/unit/unit.test.ts'],
        outdir: 'out/test/unit',
        alias: { vscode: './test/unit/vscode.ts' },
        sourcemap: 'inline',
    });
}
