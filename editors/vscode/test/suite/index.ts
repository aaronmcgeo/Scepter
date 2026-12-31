// Runs inside VS Code: collect the tests and run them. TEST_GREP=word runs only some.

import * as path from 'node:path';
import Mocha from 'mocha';

export function run(): Promise<void> {
    const mocha = new Mocha({ ui: 'bdd', timeout: 120_000, color: true });
    const only = process.env['TEST_GREP'];
    if (only !== undefined) {
        mocha.grep(only);
    }
    const bare = process.env['SCEPTER_TEST_SERVER'] !== undefined;
    mocha.addFile(path.join(__dirname, bare ? 'package.test.js' : 'extension.test.js'));
    return new Promise((resolve, reject) => {
        const runner = mocha.run((failures) => {
            if (failures > 0) {
                reject(new Error(`${failures} tests failed`));
            } else if (runner.total === 0) {
                reject(new Error(`no test is called "${only}"`));
            } else {
                resolve();
            }
        });
    });
}
