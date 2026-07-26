#!/usr/bin/env bash
set -euo pipefail

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
kero_bin="${KERO_BIN:-$root_dir/.kero-build/kero}"
mojo_bin="${MOJO:-$(command -v mojo || true)}"
source_path="${KERO_STAGE2_SOURCE:-$root_dir/.kero-build/kero-stage2.mojo}"
output_path="${KERO_STAGE2_OUTPUT:-$root_dir/.kero-build/kero-stage2}"
manifest_path="${KERO_STAGE2_MANIFEST:-$output_path.manifest}"

for tool in "$kero_bin" "$mojo_bin"; do
  if [[ ! -x "$tool" ]]; then
    echo "stage-2 probe tool is missing or not executable: $tool" >&2
    exit 2
  fi
done

hash_file() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
    return
  fi
  sha256sum "$1" | awk '{print $1}'
}

facts_path="${source_path}.seed.json"
"$kero_bin" selfhost --stage2 --out="$source_path"
if ! grep -q '"valid": true' "$facts_path"; then
  echo "stage-2 probe did not produce valid seed facts: $facts_path" >&2
  exit 1
fi
if ! grep -q '^def normalize_path' "$source_path"; then
  echo "stage-2 probe is missing translated Kero pass: $source_path" >&2
  exit 1
fi
if grep -q '^fn normalize_path' "$source_path"; then
  echo "stage-2 probe still contains Kero function syntax: $source_path" >&2
  exit 1
fi

repro_dir="$(mktemp -d "$root_dir/.kero-build/stage2-repro.XXXXXX")"
trap 'rm -rf "$repro_dir"' EXIT
repro_source="$repro_dir/kero-stage2.mojo"
repro_facts="${repro_source}.seed.json"
"$kero_bin" selfhost --stage2 --out="$repro_source" >/dev/null
if ! cmp -s "$source_path" "$repro_source"; then
  echo "stage-2 source generation is not deterministic: $source_path" >&2
  exit 1
fi
if ! cmp -s "$facts_path" "$repro_facts"; then
  echo "stage-2 seed facts are not deterministic: $facts_path" >&2
  exit 1
fi

"$mojo_bin" build "$source_path" -o "$output_path"
actual="$("$output_path")"
if ! grep -q '^input=compiler/source.kero$' <<<"$actual"; then
  printf 'stage-2 probe default input mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^normalized=compiler/source.kero$' <<<"$actual"; then
  printf 'stage-2 probe normalization mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.stage2.compiler.v0$' <<<"$actual"; then
  printf 'stage-2 compiler entrypoint schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^source-words=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe lexical fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^source-tokens=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^source-lines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe line fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^source-indent=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe indentation fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.scalar.mlir.v0$' <<<"$actual"; then
  printf 'stage-2 scalar lowering schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.origin.v0$' <<<"$actual"; then
  printf 'stage-2 probe origin schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^valid=true$' <<<"$actual"; then
  printf 'stage-2 probe origin validity mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.diagnostics.v0$' <<<"$actual"; then
  printf 'stage-2 probe diagnostic schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^code=K0000$' <<<"$actual"; then
  printf 'stage-2 probe diagnostic code mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^valid=true$' <<<"$actual"; then
  printf 'stage-2 probe diagnostic validity mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^message=source accepted$' <<<"$actual"; then
  printf 'stage-2 probe diagnostic message mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^code=K0001$' <<<"$actual"; then
  printf 'stage-2 probe invalid diagnostic code mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^valid=false$' <<<"$actual"; then
  printf 'stage-2 probe invalid diagnostic validity mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^message=invalid\\nspan$' <<<"$actual"; then
  printf 'stage-2 probe diagnostic escaping mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.imports.v0$' <<<"$actual"; then
  printf 'stage-2 probe import schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^imports=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe import fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.names.v0$' <<<"$actual"; then
  printf 'stage-2 probe name schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^definitions=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe name fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.bindings.v0$' <<<"$actual"; then
  printf 'stage-2 probe binding schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^bindings=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe binding fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.tokens.v0$' <<<"$actual"; then
  printf 'stage-2 probe token schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tokens=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^words=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token word count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^strings=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token string count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^punctuation=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token punctuation count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^newlines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe token newline count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^token=word@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe token word origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^token=string@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe token string origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^token=punct@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe token punctuation origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^token=newline@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe token newline origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.layout.lines.v0$' <<<"$actual"; then
  printf 'stage-2 probe layout schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^significant=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe layout significant-line mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^indents=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe layout indent mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^dedents=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe layout dedent mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^layout=root@[0-9]+:[0-9]+ indent=0$' <<<"$actual"; then
  printf 'stage-2 probe layout root origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^layout=indent@[0-9]+:[0-9]+ indent=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe layout indent origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^layout=dedent@[0-9]+:[0-9]+ indent=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe layout dedent origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^layout=eof-dedent@[0-9]+:[0-9]+ indent=0$' <<<"$actual"; then
  printf 'stage-2 probe layout EOF dedent mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.logical.v0$' <<<"$actual"; then
  printf 'stage-2 probe logical syntax schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^logical-statements=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe logical statement count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^continued-statements=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe continued statement count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^continued-lines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe continued line count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^max-delimiter-depth=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe delimiter depth mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^logical=[0-9]+:declaration-function@[0-9]+:[0-9]+ lines=[1-9][0-9]* indent=0 depth=0 parent=-1 suite=true$' <<<"$actual"; then
  printf 'stage-2 probe logical declaration mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^logical=[0-9]+:expression@[0-9]+:[0-9]+ lines=[2-9][0-9]* indent=[1-9][0-9]* depth=0 parent=[0-9]+ suite=false$' <<<"$actual"; then
  printf 'stage-2 probe logical continuation mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^logical=[1-9][0-9]*:var@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* depth=0 parent=0 suite=false$' <<<"$actual"; then
  printf 'stage-2 probe logical ancestry mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.logical-items.v0$' <<<"$actual"; then
  printf 'stage-2 probe logical-items schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^logical-item=[0-9]+:(token|trivia)@[0-9]+:[0-9]+ logical=[0-9]+ token=(-1|[0-9]+) kind=(word|string|punct|newline|whitespace|comment)$' <<<"$actual"; then
  printf 'stage-2 probe logical-items origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.ast-items.v0$' <<<"$actual"; then
  printf 'stage-2 probe AST-item schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree-nodes=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe AST-item tree count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^attached=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe AST-item attachment count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^ast-item=0:token@[0-9]+:[0-9]+ logical=0 tree=0 tree-kind=declaration-function parent=-1 scope=-1 clause=-1 suite=true token=[0-9]+ kind=word$' <<<"$actual"; then
  printf 'stage-2 probe AST-item root attachment mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^ast-item=[1-9][0-9]*:trivia@[0-9]+:[0-9]+ logical=[1-9][0-9]* tree=[1-9][0-9]* tree-kind=[a-z-]+ parent=[0-9]+ scope=[0-9]+ clause=-1 suite=false token=-1 kind=whitespace$' <<<"$actual"; then
  printf 'stage-2 probe AST-item nested attachment mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^orphan-items=0$' <<<"$actual"; then
  printf 'stage-2 probe AST-item orphan mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.tree.v0$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statements=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree statement count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^suites=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree suite count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^clauses=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree clause count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^orphan-clauses=0$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree orphan clause mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree=0:declaration-function@[0-9]+:[0-9]+ lines=[1-9][0-9]* indent=0 parent=-1 scope=-1 clause=-1 expr=none suite=true$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree root mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree=[1-9][0-9]*:var@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=0 scope=0 clause=-1 expr=literal suite=false$' <<<"$actual"; then
  printf 'stage-2 probe syntax tree nested statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.statements.v0$' <<<"$actual"; then
  printf 'stage-2 probe statement schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statements=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe statement count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^suites=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe suite count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^expressions=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe expression count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statement=declaration-function@[0-9]+:[0-9]+ indent=0 suite=true$' <<<"$actual"; then
  printf 'stage-2 probe declaration statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statement=var@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=false$' <<<"$actual"; then
  printf 'stage-2 probe binding statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statement=for@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=true$' <<<"$actual"; then
  printf 'stage-2 probe loop statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statement=if@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=true$' <<<"$actual"; then
  printf 'stage-2 probe branch statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^statement=return@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=false$' <<<"$actual"; then
  printf 'stage-2 probe return statement mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.declarations.v0$' <<<"$actual"; then
  printf 'stage-2 probe declaration schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^functions=21$' <<<"$actual"; then
  printf 'stage-2 probe declaration count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^function=normalize_path@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe declaration origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.source.facts.v0$' <<<"$actual"; then
  printf 'stage-2 probe fact schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.signatures.v0$' <<<"$actual"; then
  printf 'stage-2 probe signature schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.facts.v0$' <<<"$actual"; then
  printf 'stage-2 probe syntax schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^declarations=21$' <<<"$actual"; then
  printf 'stage-2 probe syntax declaration count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^structs=0$' <<<"$actual"; then
  printf 'stage-2 probe syntax struct count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^declaration=function:normalize_path@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe syntax declaration origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^delimiters=balanced$' <<<"$actual"; then
  printf 'stage-2 probe syntax balance mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^function=normalize_path params=1 async=false blocking=false using=false@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe signature fact mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^words=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe fact words mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tokens=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe fact tokens mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^lines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe fact lines mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^indent-max=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe fact indentation mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^stage=45$' <<<"$actual"; then
  printf 'stage-2 probe driver mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-token-groups.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-token-group schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^expression-token-group=[0-9]+:(word|string|punct|newline)@[0-9]+:[0-9]+ root=[0-9]+ group=(-1|[0-9]+)$' <<<"$actual"; then
  printf 'stage-2 probe expression-token-group origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-parser-input.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-parser-input schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^parser-token=[0-9]+:(word|string|punct|newline)@[0-9]+:[0-9]+ root=[0-9]+ group=(-1|[0-9]+) group-parent=(-1|[0-9]+) group-depth=(-1|[0-9]+) operator=(-1|[0-9]+) operator-word=(-1|[^ ]+) operator-parent=(-1|[0-9]+) operator-role=(none|[a-z-]+) operator-status=(none|classified|ambiguous) context=(none|[a-z-]+)$' <<<"$actual"; then
  printf 'stage-2 probe expression-parser-input origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-terms.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-term schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^term=[0-9]+@[0-9]+:[0-9]+ root=[0-9]+ first=[0-9]+ last=[0-9]+ group=(-1|[0-9]+) leading-operator=(-1|[0-9]+(,[0-9]+)*) leading-role=(none|mixed|[a-z-]+) leading-status=(none|mixed|classified|ambiguous) trailing-operator=(-1|[0-9]+(,[0-9]+)*) trailing-role=(none|mixed|[a-z-]+) trailing-status=(none|mixed|classified|ambiguous) context=(none|mixed|[a-z-]+)$' <<<"$actual"; then
  printf 'stage-2 probe expression-term origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tree.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-tree schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree-root expression=[0-9]+:[a-z-]+:[a-z-]+@[0-9]+:[0-9]+ tree=[0-9]+ lines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe expression-tree root mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree-operator precedence-node=[0-9]+:[^ ]+@[0-9]+:[0-9]+ root=[0-9]+ parent=(-1|[0-9]+) depth=[0-9]+ role=[a-z-]+ class=[a-z-]+ tier=[a-z0-9-]+ rank=[a-z0-9-]+ assoc=[a-z-]+ context=[a-z-]+ status=(classified|ambiguous)$' <<<"$actual"; then
  printf 'stage-2 probe expression-tree operator mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree-term term=[0-9]+@[0-9]+:[0-9]+ root=[0-9]+ first=[0-9]+ last=[0-9]+ group=(-1|[0-9]+) leading-operator=(-1|[0-9]+(,[0-9]+)*) leading-role=(none|mixed|[a-z-]+) leading-status=(none|mixed|classified|ambiguous) trailing-operator=(-1|[0-9]+(,[0-9]+)*) trailing-role=(none|mixed|[a-z-]+) trailing-status=(none|mixed|classified|ambiguous) context=(none|mixed|[a-z-]+)$' <<<"$actual"; then
  printf 'stage-2 probe expression-tree term mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^tree-edge=(container|precedence|term-span) source=(root|group|operator):(-1|[0-9]+) target=(group|operator|term):[0-9]+ root=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe expression-tree edge mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-resolution.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression resolution schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^references=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe expression resolution reference count mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^resolution-link=[0-9]+:[^@ ]+@[0-9]+:[0-9]+ root=[0-9]+ scope=(-1|[0-9]+) atom=(-1|[0-9]+) term=(-1|[0-9]+) atom-root=(-1|[0-9]+) source-status=(local|outer|module|unresolved) status=(resolved|deferred|ambiguous) target-kind=(binding|definition|none) target=(-1|[0-9]+) reason=[a-z-]+$' <<<"$actual"; then
  printf 'stage-2 probe expression resolution link mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operands.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression operand schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^operand-link=[0-9]+:[^@ ]+@[0-9]+:[0-9]+ root=[0-9]+ parent=(-1|[0-9]+) role=[a-z-]+ status=(classified|ambiguous) left-term=(-1|[0-9]+) left-span=(-1|[0-9]+:[0-9]+) left-status=(attached|absent|ambiguous|not-applicable|unresolved) right-term=(-1|[0-9]+) right-span=(-1|[0-9]+:[0-9]+) right-status=(attached|absent|ambiguous|not-applicable|unresolved)$' <<<"$actual"; then
  printf 'stage-2 probe expression operand link mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operator-edges.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression operator-edge schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:[^@ ]+@[0-9]+:[0-9]+ root=[0-9]+ parent=(-1|[0-9]+) role=(infix|prefix|primary|postfix|delimiter) class=[a-z0-9-]+ status=(classified|ambiguous) left-kind=(none|term|operator|atom) left-id=(-1|[0-9]+) left-span=(-1|[0-9]+:[0-9]+) left-status=(attached|ambiguous|absent|not-applicable|unsupported) left-target-status=(none|lexical|classified|ambiguous) right-kind=(none|term|operator|atom) right-id=(-1|[0-9]+) right-span=(-1|[0-9]+:[0-9]+) right-status=(attached|ambiguous|absent|not-applicable|unsupported) right-target-status=(none|lexical|classified|ambiguous)$' <<<"$actual"; then
  printf 'stage-2 probe expression operator-edge link mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tokens.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-token schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^expression-token=[0-9]+:(word|string|punct|newline)@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe expression-token origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.trivia.v0$' <<<"$actual"; then
  printf 'stage-2 probe trivia schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^trivia=(whitespace|comment)@[0-9]+:[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe trivia origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-trivia.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-trivia schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^expression-trivia=(whitespace|comment)@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe expression-trivia origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-items.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-items schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^expression-item=[0-9]+:(token|trivia)@[0-9]+:[0-9]+ root=[0-9]+ token=(-1|[0-9]+) kind=(word|string|punct|newline|whitespace|comment)$' <<<"$actual"; then
  printf 'stage-2 probe expression-items origin mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-forest.v0$' <<<"$actual"; then
  printf 'stage-2 probe expression-forest schema mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^forest-root expression=[0-9]+:[a-z-]+:[a-z-]+@[0-9]+:[0-9]+ tree=[0-9]+ lines=[1-9][0-9]*$' <<<"$actual"; then
  printf 'stage-2 probe expression-forest root mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
if ! grep -Eq '^forest-edge=precedence source=root:[0-9]+ target=operator:[0-9]+ root=[0-9]+$' <<<"$actual"; then
  printf 'stage-2 probe expression-forest root edge mismatch:\n%s\n' "$actual" >&2
  exit 1
fi
custom="$("$output_path" examples/scalar_add.kero)"
run_cli="$($kero_bin run examples/scalar_add.kero)"
if ! grep -q '^run: Kero seed runtime$' <<<"$run_cli"; then
  printf 'stage-2 probe CLI run header mismatch:\n%s\n' "$run_cli" >&2
  exit 1
fi
if ! grep -q '^result=42$' <<<"$run_cli"; then
  printf 'stage-2 probe CLI run result mismatch:\n%s\n' "$run_cli" >&2
  exit 1
fi
if ! grep -q '^diagnostics=0$' <<<"$run_cli"; then
  printf 'stage-2 probe CLI run diagnostics mismatch:\n%s\n' "$run_cli" >&2
  exit 1
fi
if ! grep -q '^input=examples/scalar_add.kero$' <<<"$custom"; then
  printf 'stage-2 probe custom input mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
if ! grep -Eq '^source-words=[1-9][0-9]*$' <<<"$custom"; then
  printf 'stage-2 probe custom lexical fact mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
if ! grep -Eq '^source-tokens=[1-9][0-9]*$' <<<"$custom"; then
  printf 'stage-2 probe custom token fact mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
if ! grep -q '^schema=kero.scalar.mlir.v0$' <<<"$custom"; then
  printf 'stage-2 scalar lowering fixture schema mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
if ! grep -q '^operation=arith.addi$' <<<"$custom"; then
  printf 'stage-2 scalar lowering operation mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
precedence="$($output_path examples/scalar_precedence.kero)"
if ! grep -q '^input=examples/scalar_precedence.kero$' <<<"$precedence"; then
  printf 'stage-2 scalar precedence input mismatch:\n%s\n' "$precedence" >&2
  exit 1
fi
if ! grep -q '^operation=arith.addi$' <<<"$precedence" || ! grep -q '^operation=arith.muli$' <<<"$precedence"; then
  printf 'stage-2 scalar precedence operation mismatch:\n%s\n' "$precedence" >&2
  exit 1
fi
bindings="$($output_path examples/scalar_bindings.kero)"
if ! grep -q '^input=examples/scalar_bindings.kero$' <<<"$bindings"; then
  printf 'stage-2 scalar bindings input mismatch:\n%s\n' "$bindings" >&2
  exit 1
fi
if ! grep -q '^operation=arith.addi$' <<<"$bindings"; then
  printf 'stage-2 scalar bindings operation mismatch:\n%s\n' "$bindings" >&2
  exit 1
fi
unary="$($output_path examples/scalar_unary.kero)"
if ! grep -q '^input=examples/scalar_unary.kero$' <<<"$unary"; then
  printf 'stage-2 scalar unary input mismatch:\n%s\n' "$unary" >&2
  exit 1
fi
if ! grep -q '^operation=arith.addi$' <<<"$unary"; then
  printf 'stage-2 scalar unary operations mismatch:\n%s\n' "$unary" >&2
  exit 1
fi
division="$($output_path examples/scalar_division.kero)"
if ! grep -q '^input=examples/scalar_division.kero$' <<<"$division"; then
  printf 'stage-2 scalar division input mismatch:\n%s\n' "$division" >&2
  exit 1
fi
if ! grep -q '^operation=arith.divsi$' <<<"$division" || ! grep -q '^operation=arith.remsi$' <<<"$division"; then
  printf 'stage-2 scalar division operations mismatch:\n%s\n' "$division" >&2
  exit 1
fi
mutation="$($output_path examples/scalar_mutation.kero)"
if ! grep -q '^input=examples/scalar_mutation.kero$' <<<"$mutation"; then
  printf 'stage-2 scalar mutation input mismatch:\n%s\n' "$mutation" >&2
  exit 1
fi
if ! grep -q '^operation=arith.constant$' <<<"$mutation"; then
  printf 'stage-2 scalar mutation operation mismatch:\n%s\n' "$mutation" >&2
  exit 1
fi
explicit_return="$($output_path examples/scalar_return.kero)"
if ! grep -q '^input=examples/scalar_return.kero$' <<<"$explicit_return"; then
  printf 'stage-2 scalar explicit-return input mismatch:\n%s\n' "$explicit_return" >&2
  exit 1
fi
if ! grep -q '^operation=arith.constant$' <<<"$explicit_return"; then
  printf 'stage-2 scalar explicit-return operation mismatch:\n%s\n' "$explicit_return" >&2
  exit 1
fi
zero_division="$($output_path examples/scalar_zero_division.kero)"
if ! grep -q '^input=examples/scalar_zero_division.kero$' <<<"$zero_division"; then
  printf 'stage-2 scalar zero-division input mismatch:\n%s\n' "$zero_division" >&2
  exit 1
fi
if ! grep -q '^schema=kero.scalar.mlir.v0$' <<<"$zero_division" || ! grep -q '^valid=false$' <<<"$zero_division"; then
  printf 'stage-2 scalar zero-division rejection mismatch:\n%s\n' "$zero_division" >&2
  exit 1
fi
if ! grep -q '^schema=kero.declarations.v0$' <<<"$custom"; then
  printf 'stage-2 probe custom declaration schema mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
if ! grep -q '^functions=1$' <<<"$custom"; then
  printf 'stage-2 probe custom declaration count mismatch:\n%s\n' "$custom" >&2
  exit 1
fi

compare_runtime_parity() {
  local fixture_path="$1"
  local fixture_name
  fixture_name="$(basename "$fixture_path" .kero)"
  local runtime_facts="$repro_dir/runtime.${fixture_name}.facts"
  local stage2_facts="$repro_dir/stage2.${fixture_name}.compiler.facts"
  local generated_output="$repro_dir/stage2.${fixture_name}.output"
  "$kero_bin" selfhost --runtime "$fixture_path" --out="$runtime_facts" >/dev/null
  "$output_path" "$fixture_path" > "$generated_output"
  sed -n '/^schema=kero.stage2.compiler.v0/,$p' "$generated_output" \
    | sed '/^stage=45$/d' \
    | sed '${/^$/d;}' \
    > "$stage2_facts"
  if ! cmp -s "$runtime_facts" "$stage2_facts"; then
    echo "Kero runtime compiler and generated stage-2 compiler facts diverged: $fixture_path" >&2
    diff -u "$runtime_facts" "$stage2_facts" >&2 || true
    exit 1
  fi
}

compare_runtime_parity examples/scalar_add.kero
compare_runtime_parity examples/scalar_sub.kero
compare_runtime_parity examples/scalar_mul.kero
compare_runtime_parity examples/scalar_precedence.kero
compare_runtime_parity examples/scalar_bindings.kero
compare_runtime_parity examples/scalar_unary.kero
compare_runtime_parity examples/scalar_division.kero
compare_runtime_parity examples/scalar_mutation.kero
compare_runtime_parity examples/scalar_return.kero
compare_runtime_parity examples/scalar_zero_division.kero
compare_runtime_parity compiler/source.kero
compare_runtime_parity compiler/source_model.kero
compare_runtime_parity tests/conformance/syntax/pass/imports.kero
compare_runtime_parity tests/conformance/syntax/pass/bindings.kero
compare_runtime_parity tests/conformance/syntax/pass/layout.kero
compare_runtime_parity tests/conformance/syntax/pass/branches.kero
compare_runtime_parity tests/conformance/syntax/pass/loops.kero
compare_runtime_parity tests/conformance/syntax/pass/closures.kero
compare_runtime_parity tests/conformance/syntax/pass/expressions-arithmetic.kero
compare_runtime_parity tests/conformance/syntax/pass/expressions-logical.kero
compare_runtime_parity tests/conformance/syntax/pass/comments.kero
compare_runtime_parity tests/conformance/syntax/pass/literals.kero
compare_runtime_parity tests/conformance/syntax/fail/bindings.kero
compare_runtime_parity tests/conformance/syntax/fail/loops.kero
compare_runtime_parity tests/conformance/syntax/fail/branches.kero
source_syntax_parity=deferred
if [[ "${KERO_FULL_SOURCE_PARITY:-0}" == "1" ]]; then
  compare_runtime_parity compiler/syntax.kero
  source_syntax_parity=true
else
  echo "stage2.source-parity=partial"
  echo "stage2.source-parity-deferred=compiler/syntax.kero (set KERO_FULL_SOURCE_PARITY=1)"
fi
if ! grep -Eq '^function=main@[0-9]+:[0-9]+$' <<<"$custom"; then
  printf 'stage-2 probe custom declaration origin mismatch:\n%s\n' "$custom" >&2
  exit 1
fi
source_model_fixture="$($output_path compiler/source_model.kero)"
if ! grep -q '^input=compiler/source_model.kero$' <<<"$source_model_fixture"; then
  printf 'stage-2 probe struct fixture input mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
if ! grep -q '^declarations=15$' <<<"$source_model_fixture"; then
  printf 'stage-2 probe struct fixture declaration count mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
if ! grep -q '^functions=11$' <<<"$source_model_fixture"; then
  printf 'stage-2 source-model function count mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
if ! grep -q '^structs=2$' <<<"$source_model_fixture"; then
  printf 'stage-2 probe struct fixture struct count mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
if ! grep -Eq '^declaration=struct:SourceId@[0-9]+:[0-9]+$' <<<"$source_model_fixture"; then
  printf 'stage-2 probe struct fixture declaration origin mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
functions_fixture="$($output_path tests/conformance/syntax/pass/functions.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/functions.kero$' <<<"$functions_fixture"; then
  printf 'stage-2 probe declaration fixture input mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -q '^functions=4$' <<<"$functions_fixture"; then
  printf 'stage-2 probe declaration fixture count mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^function=plain@[0-9]+:[0-9]+$' <<<"$functions_fixture"; then
  printf 'stage-2 probe declaration fixture origin mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^function=generic params=2 async=true blocking=false using=true@[0-9]+:[0-9]+$' <<<"$functions_fixture"; then
  printf 'stage-2 probe signature fixture mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.parameters.v0$' <<<"$functions_fixture"; then
  printf 'stage-2 parameter fixture schema mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -q '^parameters=6$' <<<"$functions_fixture"; then
  printf 'stage-2 parameter fixture count mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -q '^function-headers=4$' <<<"$functions_fixture"; then
  printf 'stage-2 parameter fixture header count mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^parameter=[0-9]+:value@[0-9]+:[0-9]+ function=plain scope=0 ownership=plain typed=true default=false$' <<<"$functions_fixture"; then
  printf 'stage-2 plain parameter candidate mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^parameter=[0-9]+:fallback@[0-9]+:[0-9]+ function=generic scope=4 ownership=plain typed=true default=true$' <<<"$functions_fixture"; then
  printf 'stage-2 default parameter candidate mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^parameter=[0-9]+:self@[0-9]+:[0-9]+ function=receiver scope=6 ownership=mut typed=true default=false$' <<<"$functions_fixture"; then
  printf 'stage-2 receiver parameter ownership mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^parameter=[0-9]+:value@[0-9]+:[0-9]+ function=receiver scope=6 ownership=owned typed=true default=false$' <<<"$functions_fixture"; then
  printf 'stage-2 ownership parameter candidate mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:value@[0-9]+:[0-9]+ root=[0-9]+ scope=0 key=0:value status=parameter binding=0$' <<<"$functions_fixture"; then
  printf 'stage-2 parameter name match mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution=[0-9]+:value@[0-9]+:[0-9]+ root=[0-9]+ scope=0 source-status=parameter status=resolved target-kind=parameter target=0 reason=parameter$' <<<"$functions_fixture"; then
  printf 'stage-2 parameter name resolution mismatch:\n%s\n' "$functions_fixture" >&2
  exit 1
fi
imports_fixture="$($output_path tests/conformance/syntax/pass/imports.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/imports.kero$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture input mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.imports.v0$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture schema mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -q '^imports=3$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture count mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -q '^bindings=4$' <<<"$imports_fixture"; then
  printf 'stage-2 import binding count mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
loops_fixture="$($output_path tests/conformance/syntax/pass/loops.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/loops.kero$' <<<"$loops_fixture"; then
  printf 'stage-2 statement fixture input mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -Eq '^statement=for@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=true$' <<<"$loops_fixture"; then
  printf 'stage-2 labeled for statement mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -Eq '^statement=while@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=true$' <<<"$loops_fixture"; then
  printf 'stage-2 labeled while statement mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -Eq '^statement=async-with@[0-9]+:[0-9]+ indent=[1-9][0-9]* suite=true$' <<<"$loops_fixture"; then
  printf 'stage-2 async-with statement mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.tree.v0$' <<<"$loops_fixture"; then
  printf 'stage-2 loop tree schema mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:nobreak@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=[0-9]+ expr=none suite=true$' <<<"$loops_fixture"; then
  printf 'stage-2 loop clause attachment mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence.v0$' <<<"$loops_fixture"; then
  printf 'stage-2 loop precedence schema mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:await@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=await tier=unary rank=2 assoc=right context=prefix$' <<<"$loops_fixture"; then
  printf 'stage-2 await precedence mismatch:\n%s\n' "$loops_fixture" >&2
  exit 1
fi
branches_fixture="$($output_path tests/conformance/syntax/pass/branches.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/branches.kero$' <<<"$branches_fixture"; then
  printf 'stage-2 branch tree fixture input mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.tree.v0$' <<<"$branches_fixture"; then
  printf 'stage-2 branch tree schema mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -q '^orphan-clauses=0$' <<<"$branches_fixture"; then
  printf 'stage-2 branch orphan clause mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:catch@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=[0-9]+ expr=none suite=true$' <<<"$branches_fixture"; then
  printf 'stage-2 catch clause attachment mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:let@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=conditional suite=true$' <<<"$branches_fixture"; then
  printf 'stage-2 conditional expression ownership mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:let@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=try suite=true$' <<<"$branches_fixture"; then
  printf 'stage-2 try expression ownership mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expressions.v0$' <<<"$branches_fixture"; then
  printf 'stage-2 branch expression schema mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:binding:conditional@[0-9]+:[0-9]+ tree=[0-9]+ lines=1$' <<<"$branches_fixture"; then
  printf 'stage-2 branch expression-root mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:binding:try@[0-9]+:[0-9]+ tree=[0-9]+ lines=1$' <<<"$branches_fixture"; then
  printf 'stage-2 try expression-root mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operators.v0$' <<<"$branches_fixture"; then
  printf 'stage-2 branch expression-operator schema mismatch:\n%s\n' "$branches_fixture" >&2
  exit 1
fi
closures_fixture="$($output_path tests/conformance/syntax/pass/closures.kero)"
if ! grep -Eq '^tree=[0-9]+:let@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=closure suite=false$' <<<"$closures_fixture"; then
  printf 'stage-2 closure expression ownership mismatch:\n%s\n' "$closures_fixture" >&2
  exit 1
fi
arithmetic_fixture="$($output_path tests/conformance/syntax/pass/expressions-arithmetic.kero)"
if ! grep -Eq '^tree=[0-9]+:let@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=binary suite=false$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression ownership mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.operators.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\.\.@[0-9]+:[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 range operator fact mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\.\.=@[0-9]+:[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 inclusive range operator fact mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:as@[0-9]+:[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 cast operator fact mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:consume@[0-9]+:[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 consume operator fact mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:await@[0-9]+:[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 await operator fact mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expressions.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:binding:range@[0-9]+:[0-9]+ tree=[0-9]+ lines=1$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-root mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expression-operators.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-operator schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\.\.@[0-9]+:[0-9]+ root=[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 range root-operator mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:as@[0-9]+:[0-9]+ root=[0-9]+ depth=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 cast root-operator mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:\.\.@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=range tier=range rank=6 assoc=non-associative context=infix$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 range precedence mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:as@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=cast-or-binder tier=cast rank=3 assoc=left-or-contextual context=cast-or-binding$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 cast precedence mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence-tree.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence-tree schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^roots=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence-tree roots mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:\+@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=infix class=add tier=additive rank=5 assoc=left context=infix status=classified$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence-tree root attachment mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:\*@[0-9]+:[0-9]+ root=[0-9]+ parent=[0-9]+ depth=0 role=infix class=multiply tier=multiplicative rank=4 assoc=left context=infix status=classified$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence-tree multiplicative attachment mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-root=[0-9]+ operators=[1-9][0-9]* nodes=[1-9][0-9]* ambiguous=[1-9][0-9]* status=ambiguous$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic precedence-tree ambiguity mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-forest.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-forest schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-operator precedence-node=[0-9]+:\+@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=infix class=add tier=additive rank=5 assoc=left context=infix status=classified$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-forest operator mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-edge=precedence source=operator:[0-9]+ target=operator:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-forest precedence edge mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-atom context-atom=[0-9]+:word:[a-z_]+@[0-9]+:[0-9]+ root=[0-9]+ depth=0 role=primary$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-forest atom mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tokens.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-token schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-token=[0-9]+:punct@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-token punctuation mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-token=[0-9]+:word@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-token word mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.trivia.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic trivia schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^trivia=whitespace@[0-9]+:[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic trivia origin mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-trivia.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-trivia schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-trivia=whitespace@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-trivia origin mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-items.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-items schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-item=[0-9]+:token@[0-9]+:[0-9]+ root=[0-9]+ token=[0-9]+ kind=word$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-items token mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-item=[0-9]+:trivia@[0-9]+:[0-9]+ root=[0-9]+ token=-1 kind=whitespace$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-items trivia mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.logical-items.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic logical-items schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^logical-item=[0-9]+:token@[0-9]+:[0-9]+ logical=[0-9]+ token=[0-9]+ kind=word$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic logical-items token mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^logical-item=[0-9]+:trivia@[0-9]+:[0-9]+ logical=[0-9]+ token=-1 kind=whitespace$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic logical-items trivia mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.ast-items.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic AST-item schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^attached=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic AST-item attachment count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^ast-item=0:token@[0-9]+:[0-9]+ logical=0 tree=0 tree-kind=declaration-function parent=-1 scope=-1 clause=-1 suite=true token=[0-9]+ kind=word$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic AST-item root attachment mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^orphan-items=0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic AST-item orphan mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-token-groups.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-token-group schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-token-group=[0-9]+:punct@[0-9]+:[0-9]+ root=[0-9]+ group=-1$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic top-level token-group mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-parser-input.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic parser-input schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-matches=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic parser-input operator joins mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^atom-matches=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic parser-input atom joins mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^parser-token=[0-9]+:punct@[0-9]+:[0-9]+ root=[0-9]+ group=(-1|[0-9]+) group-parent=(-1|[0-9]+) group-depth=(-1|[0-9]+) operator=(-1|[0-9]+) operator-word=(-1|[^ ]+) operator-parent=(-1|[0-9]+) operator-role=(none|[a-z-]+) operator-status=(none|classified|ambiguous) context=(none|[a-z-]+)$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic parser-input token mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-terms.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-term schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^terms=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-term count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-boundaries=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-term operator mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^term=[0-9]+@[0-9]+:[0-9]+ root=[0-9]+ first=[0-9]+ last=[0-9]+ group=(-1|[0-9]+) leading-operator=(-1|[0-9]+(,[0-9]+)*) leading-role=(none|mixed|[a-z-]+) leading-status=(none|mixed|classified|ambiguous) trailing-operator=(-1|[0-9]+(,[0-9]+)*) trailing-role=(none|mixed|[a-z-]+) trailing-status=(none|mixed|classified|ambiguous) context=(none|mixed|[a-z-]+)$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-term origin mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tree.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-tree schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^terms=[1-9][0-9]*$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-tree term count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree-operator precedence-node=[0-9]+:\+@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=infix class=add tier=additive rank=5 assoc=left context=infix status=classified$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-tree root operator mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree-edge=precedence source=operator:[0-9]+ target=operator:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-tree precedence edge mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree-edge=term-span source=root:[0-9]+ target=term:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic expression-tree term edge mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atoms.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic atom schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^atom=[0-9]+:keyword:await@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 await atom mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atom-context.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic atom-context schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^context-atom=[0-9]+:word:[a-z_]+@[0-9]+:[0-9]+ root=[0-9]+ depth=0 role=primary$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic atom-context role mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-references.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic reference schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^reference=[0-9]+:next@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ key=[0-9]+:next$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic reference candidate mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operands.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operand schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^precedence-nodes=10$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operand precedence count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-tokens=8$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operand token count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^operators-attached=6$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operand attachment count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^ambiguous=2$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operand ambiguity count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operand-link=[0-9]+:\*@[^ ]+ root=[0-9]+ parent=[0-9]+ role=infix status=classified left-term=[0-9]+ left-span=[0-9]+:[0-9]+ left-status=attached right-term=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic multiplicative operand link mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operand-link=[0-9]+:await@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 role=prefix status=classified left-term=-1 left-span=-1 left-status=not-applicable right-term=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic prefix operand link mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operator-edges.v0$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge schema mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^roots=6$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge root count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^precedence-nodes=10$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge precedence count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-edges=14$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^operators-with-edges=8$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic attached-operator count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^left-attached=6$' <<<"$arithmetic_fixture" || ! grep -q '^right-attached=8$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge side count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-children=4$' <<<"$arithmetic_fixture" || ! grep -q '^term-children=6$' <<<"$arithmetic_fixture" || ! grep -q '^atom-children=4$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge target-kind count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -q '^ambiguous=2$' <<<"$arithmetic_fixture" || ! grep -q '^unsupported=0$' <<<"$arithmetic_fixture" || ! grep -q '^unattached=2$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic operator-edge status count mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:\.\.@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 role=infix class=range status=classified left-kind=atom left-id=[0-9]+ left-span=[0-9]+:[0-9]+ left-status=attached left-target-status=lexical right-kind=atom right-id=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached right-target-status=lexical$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic range operator-edge mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:\+@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 role=infix class=add status=classified left-kind=operator left-id=[0-9]+ left-span=[0-9]+:[0-9]+ left-status=attached left-target-status=classified right-kind=operator right-id=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached right-target-status=classified$' <<<"$arithmetic_fixture"; then
  printf 'stage-2 arithmetic nested additive operator-edge mismatch:\n%s\n' "$arithmetic_fixture" >&2
  exit 1
fi
logical_fixture="$($output_path tests/conformance/syntax/pass/expressions-logical.kero)"
if ! grep -Eq '^tree=[0-9]+:let@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=logical suite=false$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression ownership mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\|\|@[0-9]+:[0-9]+ depth=0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical-or operator fact mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\&\&@[0-9]+:[0-9]+ depth=0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical-and operator fact mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\?\?@[0-9]+:[0-9]+ depth=0$' <<<"$logical_fixture"; then
  printf 'stage-2 coalescing operator fact mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.operators.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical operator schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expressions.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:binding:logical@[0-9]+:[0-9]+ tree=[0-9]+ lines=1$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-root mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expression-operators.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-operator schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\|\|@[0-9]+:[0-9]+ root=[0-9]+ depth=0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical root-operator mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical precedence schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:\|\|@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=logical-or tier=or rank=9 assoc=left context=infix$' <<<"$logical_fixture"; then
  printf 'stage-2 logical-or precedence mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:\?\?@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=coalesce tier=coalesce rank=10 assoc=right context=infix$' <<<"$logical_fixture"; then
  printf 'stage-2 coalesce precedence mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence-tree.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical precedence-tree schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:\?\?@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=infix class=coalesce tier=coalesce rank=10 assoc=right context=infix status=classified$' <<<"$logical_fixture"; then
  printf 'stage-2 logical precedence-tree root mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:\|\|@[0-9]+:[0-9]+ root=[0-9]+ parent=[0-9]+ depth=0 role=infix class=logical-or tier=or rank=9 assoc=left context=infix status=classified$' <<<"$logical_fixture"; then
  printf 'stage-2 logical precedence-tree attachment mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:&&@[0-9]+:[0-9]+ root=[0-9]+ parent=[0-9]+ depth=0 role=infix class=logical-and tier=and rank=8 assoc=left context=infix status=classified$' <<<"$logical_fixture"; then
  printf 'stage-2 logical-and precedence-tree attachment mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:>@[0-9]+:[0-9]+ root=[0-9]+ parent=[0-9]+ depth=0 role=infix class=greater-than tier=comparison rank=7 assoc=non-associative context=infix status=classified$' <<<"$logical_fixture"; then
  printf 'stage-2 comparison precedence-tree attachment mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operator-edges.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical operator-edge schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^roots=2$' <<<"$logical_fixture" || ! grep -q '^precedence-nodes=5$' <<<"$logical_fixture"; then
  printf 'stage-2 logical operator-edge header mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-edges=10$' <<<"$logical_fixture" || ! grep -q '^operator-children=3$' <<<"$logical_fixture"; then
  printf 'stage-2 logical nested-edge count mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^ambiguous=0$' <<<"$logical_fixture" || ! grep -q '^unsupported=0$' <<<"$logical_fixture" || ! grep -q '^unattached=0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical operator-edge status mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:\?\?@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 role=infix class=coalesce status=classified left-kind=operator left-id=[0-9]+ left-span=[0-9]+:[0-9]+ left-status=attached left-target-status=classified right-kind=atom right-id=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached right-target-status=lexical$' <<<"$logical_fixture"; then
  printf 'stage-2 logical coalesce operator-edge mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-forest.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-forest schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-edge=precedence source=root:[0-9]+ target=operator:[0-9]+ root=[0-9]+$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-forest root edge mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tokens.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-token schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-token=.+ root=[0-9]+$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-token origin mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-token-groups.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical expression-token-group schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atoms.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical atom schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^atom=[0-9]+:literal:false@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$logical_fixture"; then
  printf 'stage-2 logical literal atom mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atom-context.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical atom-context schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^context-atom=[0-9]+:literal:false@[0-9]+:[0-9]+ root=[0-9]+ depth=0 role=literal$' <<<"$logical_fixture"; then
  printf 'stage-2 logical atom-context role mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-references.v0$' <<<"$logical_fixture"; then
  printf 'stage-2 logical reference schema mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
if ! grep -Eq '^reference=[0-9]+:a@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ key=[0-9]+:a$' <<<"$logical_fixture"; then
  printf 'stage-2 logical reference candidate mismatch:\n%s\n' "$logical_fixture" >&2
  exit 1
fi
layout_fixture="$($output_path tests/conformance/syntax/pass/layout.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/layout.kero$' <<<"$layout_fixture"; then
  printf 'stage-2 logical layout fixture input mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^logical=[0-9]+:expression@[0-9]+:[0-9]+ lines=[2-9][0-9]* indent=[1-9][0-9]* depth=0 parent=[0-9]+ suite=false$' <<<"$layout_fixture"; then
  printf 'stage-2 logical multiline fixture mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:else@[0-9]+:[0-9]+ lines=1 indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=[0-9]+ expr=none suite=true$' <<<"$layout_fixture"; then
  printf 'stage-2 tree clause fixture mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^tree=[0-9]+:expression@[0-9]+:[0-9]+ lines=[2-9][0-9]* indent=[1-9][0-9]* parent=[0-9]+ scope=[0-9]+ clause=-1 expr=call suite=false$' <<<"$layout_fixture"; then
  printf 'stage-2 call expression ownership mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expressions.v0$' <<<"$layout_fixture"; then
  printf 'stage-2 layout expression schema mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:statement:call@[0-9]+:[0-9]+ tree=[0-9]+ lines=[2-9][0-9]*$' <<<"$layout_fixture"; then
  printf 'stage-2 layout expression-root mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-groups.v0$' <<<"$layout_fixture"; then
  printf 'stage-2 layout group schema mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -Eq '^group=[0-9]+:paren@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=1$' <<<"$layout_fixture"; then
  printf 'stage-2 multiline group mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operators.v0$' <<<"$layout_fixture"; then
  printf 'stage-2 layout expression-operator schema mismatch:\n%s\n' "$layout_fixture" >&2
  exit 1
fi
closures_operator_fixture="$($output_path tests/conformance/syntax/pass/closures.kero)"
if ! grep -Eq '^operator=[0-9]+:=>@[0-9]+:[0-9]+ depth=0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure operator fact mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expressions.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression=[0-9]+:binding:closure@[0-9]+:[0-9]+ tree=[0-9]+ lines=1$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-root mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^schema=kero.syntax.expression-operators.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-operator schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:=>@[0-9]+:[0-9]+ root=[0-9]+ depth=0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure root-operator mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure precedence schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:=>@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=closure-separator tier=delimiter rank=0 assoc=none context=closure$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure precedence mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence-tree.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure precedence-tree schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:=>@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=delimiter class=closure-separator tier=delimiter rank=0 assoc=none context=closure status=classified$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure precedence-tree delimiter mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-forest.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-forest schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-operator precedence-node=[0-9]+:=>@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=delimiter class=closure-separator tier=delimiter rank=0 assoc=none context=closure status=classified$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-forest delimiter mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operator-edges.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure operator-edge schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^precedence-nodes=5$' <<<"$closures_operator_fixture" || ! grep -q '^operator-edges=6$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure operator-edge count mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-children=0$' <<<"$closures_operator_fixture" || ! grep -q '^unsupported=2$' <<<"$closures_operator_fixture" || ! grep -q '^unattached=2$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure delimiter status mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:=>@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 role=delimiter class=closure-separator status=classified left-kind=none left-id=-1 left-span=-1 left-status=unsupported left-target-status=none right-kind=none right-id=-1 right-span=-1 right-status=unsupported right-target-status=none$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure delimiter operator-edge mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tokens.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-token schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-token-groups.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure expression-token-group schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expression-token-group=[0-9]+:word@[0-9]+:[0-9]+ root=[0-9]+ group=[0-9]+$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure grouped token mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-groups.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure group schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^group=[0-9]+:bracket@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=1$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure capture group mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atoms.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure atom schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^atom=[0-9]+:keyword:fn@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure keyword atom mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atom-context.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure atom-context schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^context-atom=[0-9]+:keyword:fn@[0-9]+:[0-9]+ root=[0-9]+ depth=0 role=keyword$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure atom-context role mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-references.v0$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure reference schema mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
if ! grep -Eq '^reference=[0-9]+:invoke@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ key=[0-9]+:invoke$' <<<"$closures_operator_fixture"; then
  printf 'stage-2 closure reference candidate mismatch:\n%s\n' "$closures_operator_fixture" >&2
  exit 1
fi
postfix_precedence_fixture="$($output_path tests/conformance/syntax/pass/postfix.kero)"
if ! grep -q '^schema=kero.syntax.expression-precedence.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix precedence schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence=operator=[0-9]+:\?\.@[0-9]+:[0-9]+ root=[0-9]+ depth=0 class=optional-member tier=postfix rank=1 assoc=left context=postfix$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 optional-member precedence mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-precedence-tree.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix precedence-tree schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^precedence-node=[0-9]+:\?@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=postfix class=propagation-or-optional tier=propagation-or-postfix rank=3-or-1 assoc=postfix-or-contextual context=postfix-or-contextual status=ambiguous$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix precedence-tree contextual status mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-forest.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix expression-forest schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^forest-operator precedence-node=[0-9]+:\?@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=0 role=postfix class=propagation-or-optional tier=propagation-or-postfix rank=3-or-1 assoc=postfix-or-contextual context=postfix-or-contextual status=ambiguous$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix expression-forest contextual status mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-operator-edges.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix operator-edge schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^precedence-nodes=4$' <<<"$postfix_precedence_fixture" || ! grep -q '^operator-edges=6$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix operator-edge count mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^operator-children=1$' <<<"$postfix_precedence_fixture" || ! grep -q '^atom-children=2$' <<<"$postfix_precedence_fixture" || ! grep -q '^ambiguous=1$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix operator-edge target mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator-edge=[0-9]+:\?\.@[0-9]+:[0-9]+ root=[0-9]+ parent=[0-9]+ role=postfix class=optional-member status=classified left-kind=operator left-id=[0-9]+ left-span=[0-9]+:[0-9]+ left-status=attached left-target-status=classified right-kind=atom right-id=[0-9]+ right-span=[0-9]+:[0-9]+ right-status=attached right-target-status=lexical$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix optional-member operator-edge mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-tokens.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix expression-token schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-token-groups.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix expression-token-group schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-groups.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix group schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^group=[0-9]+:paren@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=1$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix group mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^groups=[1-9][0-9]*$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix group count mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-nodes.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix node schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^roots=[1-9][0-9]*$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix node-root count mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^nodes=[1-9][0-9]*$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix node count mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^node=root expression=[0-9]+:binding:[a-z-]+@[0-9]+:[0-9]+ tree=[0-9]+ lines=1 parent=-1$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix root-node mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^node=group group=[0-9]+:paren@[0-9]+:[0-9]+ root=[0-9]+ parent=-1 depth=1$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix group-node mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atoms.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix atom schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^atom=[0-9]+:word:call@[0-9]+:[0-9]+ root=[0-9]+$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix atom mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-atom-context.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix atom-context schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^context-atom=[0-9]+:word:call@[0-9]+:[0-9]+ root=[0-9]+ depth=0 role=callee$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix atom-context role mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-references.v0$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix reference schema mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
if ! grep -Eq '^reference=[0-9]+:call@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ key=[0-9]+:call$' <<<"$postfix_precedence_fixture"; then
  printf 'stage-2 postfix reference candidate mismatch:\n%s\n' "$postfix_precedence_fixture" >&2
  exit 1
fi
comments_operator_fixture="$($output_path tests/conformance/syntax/pass/comments.kero)"
if ! grep -q '^schema=kero.syntax.operators.v0$' <<<"$comments_operator_fixture"; then
  printf 'stage-2 comment operator schema mismatch:\n%s\n' "$comments_operator_fixture" >&2
  exit 1
fi
if ! grep -q '^operators=1$' <<<"$comments_operator_fixture"; then
  printf 'stage-2 comment operator filtering mismatch:\n%s\n' "$comments_operator_fixture" >&2
  exit 1
fi
literals_operator_fixture="$($output_path tests/conformance/syntax/pass/literals.kero)"
if ! grep -q '^schema=kero.syntax.operators.v0$' <<<"$literals_operator_fixture"; then
  printf 'stage-2 literal operator schema mismatch:\n%s\n' "$literals_operator_fixture" >&2
  exit 1
fi
if grep -Eq '^operator=[0-9]+:\+@[0-9]+:[0-9]+ depth=0$' <<<"$literals_operator_fixture"; then
  printf 'stage-2 literal string operator filtering mismatch:\n%s\n' "$literals_operator_fixture" >&2
  exit 1
fi
bindings_fail="$($output_path tests/conformance/syntax/fail/bindings.kero)"
if ! grep -q '^schema=kero.syntax.diagnostics.v0$' <<<"$bindings_fail"; then
  printf 'stage-2 binding diagnostic schema mismatch:\n%s\n' "$bindings_fail" >&2
  exit 1
fi
if ! grep -Eq '^diagnostic=P1002@[0-9]+:[0-9]+ message=binding requires an initializer$' <<<"$bindings_fail"; then
  printf 'stage-2 binding diagnostic mismatch:\n%s\n' "$bindings_fail" >&2
  exit 1
fi
loops_fail="$($output_path tests/conformance/syntax/fail/loops.kero)"
if ! grep -Eq "^diagnostic=P1003@[0-9]+:[0-9]+ message=suite header requires ':'$" <<<"$loops_fail"; then
  printf 'stage-2 loop diagnostic mismatch:\n%s\n' "$loops_fail" >&2
  exit 1
fi
branches_fail="$($output_path tests/conformance/syntax/fail/branches.kero)"
if ! grep -Eq "^diagnostic=P1003@[0-9]+:[0-9]+ message=suite header requires ':'$" <<<"$branches_fail"; then
  printf 'stage-2 branch diagnostic mismatch:\n%s\n' "$branches_fail" >&2
  exit 1
fi
syntax_fixture="$($output_path compiler/syntax.kero)"
if ! grep -q '^input=compiler/syntax.kero$' <<<"$syntax_fixture"; then
  printf 'stage-2 logical syntax fixture input mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -Eq '^logical=[0-9]+:declaration-function@[0-9]+:[0-9]+ lines=[2-9][0-9]* indent=0 depth=0 parent=-1 suite=true$' <<<"$syntax_fixture"; then
  printf 'stage-2 logical multiline declaration mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.operators.v0$' <<<"$syntax_fixture"; then
  printf 'stage-2 syntax operator schema mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operators=[1-9][0-9]*$' <<<"$syntax_fixture"; then
  printf 'stage-2 syntax operator count mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -Eq '^operator=[0-9]+:\+@[0-9]+:[0-9]+ depth=[1-9][0-9]*$' <<<"$syntax_fixture"; then
  printf 'stage-2 nested operator depth mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expressions.v0$' <<<"$syntax_fixture"; then
  printf 'stage-2 syntax expression schema mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -Eq '^expressions=[1-9][0-9]*$' <<<"$syntax_fixture"; then
  printf 'stage-2 syntax expression count mismatch:\n%s\n' "$syntax_fixture" >&2
  exit 1
fi
if ! grep -Eq '^import=from:collections\.map@[0-9]+:[0-9]+$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture path mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^import-binding=2:from binding=Map target=collections\.map\.Map alias=Map$' <<<"$imports_fixture"; then
  printf 'stage-2 import binding mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^import-binding=3:from binding=MapEntry target=collections\.map\.Entry alias=MapEntry$' <<<"$imports_fixture"; then
  printf 'stage-2 import alias binding mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.names.v0$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture name schema mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -q '^definitions=1$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture definition count mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^definition=0:function:imports:public@[0-9]+:[0-9]+$' <<<"$imports_fixture"; then
  printf 'stage-2 import fixture definition fact mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:MapEntry@[0-9]+:[0-9]+ root=[0-9]+ scope=-1 key=-1:MapEntry status=import binding=3$' <<<"$imports_fixture"; then
  printf 'stage-2 import alias name match mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:MapEntry@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ key=[0-9]+:MapEntry status=import binding=3$' <<<"$imports_fixture"; then
  printf 'stage-2 import body name match mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution=[0-9]+:MapEntry@[0-9]+:[0-9]+ root=[0-9]+ scope=[0-9]+ source-status=import status=resolved target-kind=import target=3 reason=import$' <<<"$imports_fixture"; then
  printf 'stage-2 import alias name resolution mismatch:\n%s\n' "$imports_fixture" >&2
  exit 1
fi
if ! grep -Eq '^definition=0:struct:SourceId:private@[0-9]+:[0-9]+$' <<<"$source_model_fixture"; then
  printf 'stage-2 source-model definition fact mismatch:\n%s\n' "$source_model_fixture" >&2
  exit 1
fi
bindings_fixture="$($output_path tests/conformance/syntax/pass/bindings.kero)"
if ! grep -q '^input=tests/conformance/syntax/pass/bindings.kero$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture input mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.bindings.v0$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture schema mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^bindings=6$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding=let@[0-9]+:[0-9]+ indent=4$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture let fact mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding=var@[0-9]+:[0-9]+ indent=4$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture var fact mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding=async-let@[0-9]+:[0-9]+ indent=4$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture async-let fact mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding=const@[0-9]+:[0-9]+ indent=0$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture const fact mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding=static@[0-9]+:[0-9]+ indent=0$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding fixture static fact mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.binding-candidates.v0$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate schema mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^candidates=6$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding-candidate=[0-9]+:let:left@[0-9]+:[0-9]+ indent=4 scope=3 key=3:left$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate left mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding-candidate=[0-9]+:let:Some@[0-9]+:[0-9]+ indent=4 scope=3 key=3:Some$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate pattern mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding-candidate=[0-9]+:async-let:pending@[0-9]+:[0-9]+ indent=4 scope=3 key=3:pending$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate async mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^binding-candidate=[0-9]+:const:answer@[0-9]+:[0-9]+ indent=0 scope=-1 key=-1:answer$' <<<"$bindings_fixture"; then
  printf 'stage-2 binding candidate const mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.names.matches.v0$' <<<"$bindings_fixture"; then
  printf 'stage-2 name match schema mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^references=12$' <<<"$bindings_fixture"; then
  printf 'stage-2 name match reference count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:left@[0-9]+:[0-9]+ root=[0-9]+ scope=3 key=3:left status=local binding=2$' <<<"$bindings_fixture"; then
  printf 'stage-2 local name match mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:mutable@[0-9]+:[0-9]+ root=[0-9]+ scope=3 key=3:mutable status=local binding=3$' <<<"$bindings_fixture"; then
  printf 'stage-2 repeated local name match mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:answer@[0-9]+:[0-9]+ root=[0-9]+ scope=-1 key=-1:answer status=module binding=-1$' <<<"$bindings_fixture"; then
  printf 'stage-2 module name match mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^match=[0-9]+:right@[0-9]+:[0-9]+ root=[0-9]+ scope=3 key=3:right status=unresolved binding=-1$' <<<"$bindings_fixture"; then
  printf 'stage-2 unresolved name match mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.names.resolution.v0$' <<<"$bindings_fixture"; then
  printf 'stage-2 name resolution schema mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^references=12$' <<<"$bindings_fixture"; then
  printf 'stage-2 name resolution reference count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^resolved=5$' <<<"$bindings_fixture"; then
  printf 'stage-2 name resolution resolved count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^deferred=7$' <<<"$bindings_fixture"; then
  printf 'stage-2 name resolution deferred count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^ambiguous=0$' <<<"$bindings_fixture"; then
  printf 'stage-2 name resolution ambiguity mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution=[0-9]+:answer@[0-9]+:[0-9]+ root=[0-9]+ scope=-1 source-status=module status=resolved target-kind=definition target=1 reason=module$' <<<"$bindings_fixture"; then
  printf 'stage-2 module name resolution mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution=[0-9]+:left@[0-9]+:[0-9]+ root=[0-9]+ scope=3 source-status=local status=resolved target-kind=binding target=2 reason=local$' <<<"$bindings_fixture"; then
  printf 'stage-2 local name resolution mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution=[0-9]+:right@[0-9]+:[0-9]+ root=[0-9]+ scope=3 source-status=unresolved status=deferred target-kind=none target=-1 reason=deferred$' <<<"$bindings_fixture"; then
  printf 'stage-2 deferred name resolution mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^schema=kero.syntax.expression-resolution.v0$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution schema mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^references=12$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution reference count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^atoms=16$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution atom count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^terms=7$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution term count mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^atom-attached=12$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution atom attachment mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^term-attached=5$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution term attachment mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -q '^orphaned=0$' <<<"$bindings_fixture"; then
  printf 'stage-2 expression resolution orphan mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution-link=[0-9]+:answer@[0-9]+:[0-9]+ root=[0-9]+ scope=-1 atom=1 term=-1 atom-root=0 source-status=module status=resolved target-kind=definition target=1 reason=module$' <<<"$bindings_fixture"; then
  printf 'stage-2 module expression resolution link mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
if ! grep -Eq '^resolution-link=[0-9]+:left@[0-9]+:[0-9]+ root=[0-9]+ scope=3 atom=9 term=2 atom-root=2 source-status=local status=resolved target-kind=binding target=2 reason=local$' <<<"$bindings_fixture"; then
  printf 'stage-2 local expression resolution link mismatch:\n%s\n' "$bindings_fixture" >&2
  exit 1
fi
source_inputs="$repro_dir/source-inputs"
printf '%s=%s\n' \
  "compiler/driver.kero" "$(hash_file "$root_dir/compiler/driver.kero")" \
  "compiler/passes.kero" "$(hash_file "$root_dir/compiler/passes.kero")" \
  "compiler/source.kero" "$(hash_file "$root_dir/compiler/source.kero")" \
  "compiler/source_model.kero" "$(hash_file "$root_dir/compiler/source_model.kero")" \
  "compiler/diagnostics.kero" "$(hash_file "$root_dir/compiler/diagnostics.kero")" \
  "compiler/imports.kero" "$(hash_file "$root_dir/compiler/imports.kero")" \
  "compiler/names.kero" "$(hash_file "$root_dir/compiler/names.kero")" \
  "compiler/bindings.kero" "$(hash_file "$root_dir/compiler/bindings.kero")" \
  "compiler/scalar.kero" "$(hash_file "$root_dir/compiler/scalar.kero")" \
  "compiler/syntax.kero" "$(hash_file "$root_dir/compiler/syntax.kero")" \
  > "$source_inputs"
printf '%s\n' \
  'schema=kero.stage2.probe.v0' \
  "sources=10" \
  'input.default=compiler/source.kero' \
  "source.inputs.sha256=$(hash_file "$source_inputs")" \
  "generated.source.sha256=$(hash_file "$source_path")" \
  "generated.facts.sha256=$(hash_file "$facts_path")" \
  "executable.sha256=$(hash_file "$output_path")" \
  "runtime.host.sha256=$(hash_file "$root_dir/src/kero/runtime.mojo")" \
  'runtime.compiler.parity=true' \
  'runtime.compiler.source.parity=true' \
  "runtime.compiler.syntax.parity=$source_syntax_parity" \
  'reproducible=true' \
  > "$manifest_path"
if ! grep -q '^schema=kero.stage2.probe.v0$' "$manifest_path"; then
  echo "stage-2 manifest schema mismatch: $manifest_path" >&2
  exit 1
fi
if ! grep -q '^reproducible=true$' "$manifest_path"; then
  echo "stage-2 manifest reproducibility mismatch: $manifest_path" >&2
  exit 1
fi
printf '%s\n' "$actual"
