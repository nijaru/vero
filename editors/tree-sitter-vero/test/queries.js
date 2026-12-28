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
  'io', 'value', 'get', 'test', 'fetch', 'dep', 'read', 'row', 'convert', 'n', 'q',
]);
assert.deepEqual(captures('highlights', 'function'), ['main', 'read', 'parse', 'print', 'advance']);
assert.deepEqual(captures('highlights', 'property'), ['amount']);
assert.deepEqual(captures('outline', 'name'), ['main', 'advance']);
assert.deepEqual(captures('locals', 'local.reference').filter(name => ['row', 'q'].includes(name)), ['row', 'row', 'q']);
assert.ok(captures('highlights', 'keyword').includes('lends'));
assert.deepEqual(captures('highlights', 'type.builtin').filter(t => ['Cursor', 'Real'].includes(t)), ['Cursor', 'Real']);
