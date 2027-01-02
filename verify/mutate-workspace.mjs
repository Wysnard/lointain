// Explicit workspace runs only. node verify/mutate-workspace.mjs [--max 10] [--seed 1] [--file crates/app/src/bar.rs]
// A sample across Rust files, independent of the ledger. Requires the Rust-enabled 100x.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { pathToFileURL } from 'node:url';

const { values } = parseArgs({ options: {
  max: { type: 'string', default: '10' },
  seed: { type: 'string', default: '1' },
  file: { type: 'string', multiple: true },
} });
const bin = fs.realpathSync(process.env.LOINTAIN_100X ?? path.join(os.homedir(), '.100x/bin/100x'));
const lib = new URL('../lib/mutate.mjs', pathToFileURL(bin));
if (!fs.existsSync(new URL('mutate-rust.mjs', lib))) throw new Error('This sweep requires 100x with cargo-mutants support.');
const { measure, readOptions, report, progressWriter, coveredFiles } = await import(lib);
const root = path.resolve(import.meta.dirname, '..');
process.env.LOINTAIN_ROOT = root;
const row = {
  id: 'lointain-workspace', level: 'sampled',
  covers: ['app', 'core', 'docs', 'engine', 'ui'].map(name => `crates/${name}/src`).join(','),
  command: 'sh verify/cargo-test.sh --mutation-workspace',
};
const files = values.file ?? coveredFiles(root, row).filter(file => file.endsWith('.rs'));
if (!files.length || files.some(file => !file.endsWith('.rs'))) throw new Error('Select Rust source files with --file.');
const result = await measure(root, row, {
  ...readOptions(values).plan, files, timeoutSec: 120, onProgress: progressWriter(),
});
if (result.errors.length) throw new Error(result.errors.join('\n'));
const output = path.join(root, 'target', 'lointain-fast');
fs.writeFileSync(output + '.json', JSON.stringify(result, null, 2));
fs.writeFileSync(output + '.txt', report(result));
console.log(`${result.survived} survived, ${result.killed} caught (${result.timedOut} timed out), ${result.invalid} invalid. See ${output}.txt`);
