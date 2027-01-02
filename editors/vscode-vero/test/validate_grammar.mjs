import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import onig from 'vscode-oniguruma';
import tm from 'vscode-textmate';

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL('../../../', import.meta.url));
const manifest = require('../package.json');
const [language] = manifest.contributes.languages;
const [contribution] = manifest.contributes.grammars;
const raw = require(`../${contribution.path}`);
assert.equal(language.id, 'vero');
assert.deepEqual(language.extensions, ['.vro']);
assert.equal(contribution.language, language.id);
assert.equal(contribution.scopeName, 'source.vero');
assert.equal(raw.scopeName, contribution.scopeName);
const config = require(`../${language.configuration}`);
for (const re of [config.wordPattern, ...Object.values(config.indentationRules)]) new RegExp(re);

await onig.loadWASM(readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm')));
// The registry compiles lazily: also check rules our examples might not visit.
let regexes = 0;
function validate(rule) {
  if (rule.include) {
    assert(rule.include.startsWith('#') && Object.hasOwn(raw.repository, rule.include.slice(1)), rule.include);
    return;
  }
  if (rule.patterns) {
    assert(Array.isArray(rule.patterns) && rule.patterns.length > 0);
    rule.patterns.forEach(validate);
  }
  assert(rule.patterns || rule.match || rule.begin);
  assert.equal('begin' in rule, 'end' in rule);
  for (const key of ['match', 'begin', 'end']) {
    if (!(key in rule)) continue;
    assert.equal(typeof rule[key], 'string');
    new onig.OnigScanner([rule[key]]).dispose();
    regexes++;
  }
}
validate(raw);
Object.values(raw.repository).forEach(validate);
const registry = new tm.Registry({
  onigLib: Promise.resolve(onig),
  loadGrammar: async scope => scope === raw.scopeName ? raw : null,
});
const grammar = await registry.loadGrammar(raw.scopeName);

function tokenize(text, file = 'snippet') {
  let state = tm.INITIAL;
  const tokens = [];
  for (const [i, line] of text.split(/\r?\n/).entries()) {
    const result = grammar.tokenizeLine(line, state, 1000);
    assert(!result.stoppedEarly, `${file}:${i + 1}: timed out`);
    state = result.ruleStack;
    for (const { startIndex, endIndex, scopes } of result.tokens) {
      const word = line.slice(startIndex, endIndex);
      if (word.trim()) tokens.push([word, scopes.at(-1)]);
    }
  }
  assert.equal(state.depth, 1, `${file}: unclosed scope`);
  return tokens;
}

function expect(tokens, examples) {
  for (const [word, prefix] of Object.entries(examples)) {
    assert(tokens.some(([text, scope]) => text === word && scope.startsWith(prefix)),
      `expected ${word} in ${prefix}, got ${tokens.filter(([t]) => t === word)}`);
  }
}

const literals = tokenize(String.raw`f"#\u{7B}{{{Record { x: "}" }}}} {f"nested {name}"}"
f"{x + # } in a comment
  1}"
b'\xFF' b"#" "\n" # done`);
expect(literals, {
  '\\u{7B}': 'constant.character.escape.unicode', '{{': 'constant.character.escape',
  '}}': 'constant.character.escape', Record: 'entity.name.type', name: 'variable.other',
  '}': 'string.quoted.double', '# } in a comment': 'comment.line',
  '\\xFF': 'constant.character.escape', '#': 'string.quoted.double.byte',
  '\\n': 'constant.character.escape', '# done': 'comment.line',
});
for (const end of ['begin', 'end']) {
  assert.equal(literals.filter(([, scope]) => scope === `punctuation.section.interpolation.${end}.vero`).length, 4);
}
expect(tokenize('"unfinished\nlet recovered = b"\\u{41}"'), { let: 'storage.type', '\\u': 'invalid.illegal' });
const numbers = '0xFe_EFu32 0b10_01 0o17 1_000int 0uint 0u8 9i64 1.25e-5f32 1e+4 1_000.01_5f64';
function numericTokens(source) {
  return tokenize(source).filter(([, scope]) => scope.startsWith('constant.numeric')).map(([t]) => t);
}
assert.deepEqual(numericTokens(numbers), numbers.split(' '));
assert.deepEqual(numericTokens('1__0 0b2 1_ 1f32 ' + '9_'.repeat(10000)), []);
assert.deepEqual(numericTokens('pair.0.1 0..2.5'), ['0', '1', '0', '2.5']);
expect(tokenize(`@must_use accessor always item(mut(data) read(policy) self) -> mut T from value self { yield mut self.item }
'outer: for n in 0..=9 { with mut x = c.item() { break 'outer } }
fn visit[...T](args: ...T) { match args { _ => true } }`), {
  '@must_use': 'entity.other.attribute-name', accessor: 'storage.type', always: 'storage.modifier',
  item: 'entity.name.function', data: 'variable.other.region', policy: 'variable.other.region',
  from: 'keyword.other', value: 'keyword.other', yield: 'keyword.control', with: 'keyword.control',
  "'outer": 'entity.name.label', '..=': 'keyword.operator', '...': 'keyword.operator', '=>': 'keyword.operator',
});
expect(tokenize(`@repr(C) pub view struct Msg { text: Str }
test "send" { scope jobs { jobs.spawn(take(msg) || send.[Msg](msg)); jobs.spawn(1, |x| x) } }
fn scan[C: Cursor[Real]](mut q: C lends(next.Some from value q)) { for let Some(x) = q.next() { project.[const xs[0]](x) } }
kernel[gpu] fn reduce(mut x: [f32]) requires x.len() <= 64 {}`), {
  project: 'entity.name.function.call', take: 'storage.modifier', const: 'storage.modifier',
  lends: 'keyword.other', Cursor: 'support.type', Real: 'support.type', '@repr': 'entity.other.attribute-name', view: 'storage.modifier', Str: 'support.type',
  test: 'storage.type.test', scope: 'keyword.control', spawn: 'keyword.control',
  send: 'entity.name.function.call', f32: 'storage.type.primitive',
  requires: 'keyword.control', '<=': 'keyword.operator',
});
expect(tokenize('fn test(read: int) { let value = x.from(read); let with = value; read(x) }'), {
  test: 'entity.name.function', read: 'variable.other', value: 'variable.other',
  from: 'entity.name.function.call', with: 'variable.other',
});

expect(tokenize('pub pure portable[f64] fn square(x: f64) -> f64 { return x * x }'), {
  pure: 'storage.modifier', portable: 'storage.modifier', fn: 'storage.type',
});
expect(tokenize('pub pure portable fn square(x: u8) -> u8 { return x.wrapping_mul(x) }'), {
  pure: 'storage.modifier', portable: 'storage.modifier', fn: 'storage.type',
});
expect(tokenize('fn ranges(a: view [u8], take b: view mut [u8], mut c: [u8]) {}'), {
  view: 'storage.modifier', mut: 'storage.modifier', u8: 'storage.type.primitive',
});

let files = 0;
for (const dir of ['examples', 'stdlib']) {
  const tokens = [];
  for (const path of readdirSync(join(root, dir), { recursive: true })) {
    if (!path.endsWith('.vro')) continue;
    const file = join(dir, path);
    const result = tokenize(readFileSync(join(root, file), 'utf8'), file);
    assert(result.some(([, scope]) => scope !== raw.scopeName), file);
    assert(!result.some(([, scope]) => scope.startsWith('invalid.')), file);
    tokens.push(...result);
    files++;
  }
  expect(tokens, dir === 'examples'
    ? { main: 'entity.name.function', '??': 'keyword.operator', Some: 'constant.language' }
    : { '@derive': 'entity.other.attribute-name', "b'": 'string.quoted.single.byte', value: 'keyword.other', implements: 'keyword.operator' });
}
registry.dispose();
console.log(`PASS: ${regexes} Oniguruma patterns, scope checks and ${files} Vero files`);
