// Loaded before vscode-tmgrammar-test, which ends with process.exit(). On Windows, Node 24 sometimes crashes
// when that happens while it is still closing something ("UV_HANDLE_CLOSING"), after the tests have passed.
// Keep the exit code, and let the program end by itself.

process.exit = (code) => {
    process.exitCode = code;
};
