// Corpus trees alone cannot detect missing or duplicate query captures.
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');

function captures(query, kind) {
  const output = execFileSync('tree-sitter', [
    'query', '--captures', `queries/${query}.scm`, 'test/queries.vro',
  ], { encoding: 'utf8' });
  return [...output.matchAll(/capture: \d+ - ([\w.]+), .*text: `([^`\n]+)`/g)]
    .filter(([, capture]) => capture === kind)
    .map(([, , text]) => text);
}

assert.deepEqual(captures('locals', 'local.definition'), [
  'io', 'value', 'get', 'test', 'fetch', 'dep', 'read', 'row',
]);
assert.deepEqual(captures('highlights', 'function'), ['main', 'read', 'print']);
assert.deepEqual(captures('highlights', 'property'), ['amount']);
