use super::*;

#[test]
fn shifting_nested_generic_closures_preserves_symbols() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'callbacks'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("src/helper/lib.vro"),
        "pub fn apply(x: int, f: (int) -> int) -> int { return f(x) }\n",
    )
    .unwrap();
    let input = root.join("src/main.vro");
    let source = r#"import .helper.apply
fn first() -> int { return 1 }
fn run[T](tag: T) -> int { return apply(first(), |x| apply(x, |y| y + 2)) }
fn main() { assert(run(1) == run(true)) }
"#;
    fs::write(&input, source).unwrap();
    let before = split_units(root, &input, None);
    assert!(before.len() >= 3);
    let mut definitions = std::collections::BTreeSet::new();
    for line in before.iter().flat_map(|(_, ir)| ir.lines()) {
        if line.starts_with("define ")
            && !line.contains("available_externally")
            && let Some((_, def)) = line.split_once("@__vero_f_")
            && def.ends_with('{')
        {
            assert!(definitions.insert(def.split_once('(').unwrap().0));
        }
    }
    // Two instances each of run and both closures, plus main and first.
    assert!(definitions.len() >= 8);
    fs::write(&input, source.replace("return 1", "# shifted\nreturn 1")).unwrap();
    let after = split_units(root, &input, None);
    for ((stem, ir), (new_stem, new_ir)) in before.iter().zip(&after) {
        assert_eq!(stem, new_stem);
        if stem == "cgu_glue" {
            assert_ne!(ir, new_ir, "shifted traps must update their coordinates");
        } else {
            assert_eq!(ir, new_ir, "line-only edit invalidated {stem}");
        }
    }
    assert_eq!(before.len(), after.len());
}

#[test]
fn indirect_c_only_keeps_adapters_in_every_split_mode() {
    let dir = optimized_package(
        "import .helper.invoke\nfn main() { print(invoke(None))? }",
        r#"
pub fn invoke(callback: Option[extern "C" fn(i32) -> i32]) -> i32 {
    if let Some(f) = callback { return unsafe { f(41) } }
    return 42
}"#,
    );
    let units = split_units(dir.path(), &dir.path().join("src/main.vro"), None);
    assert_eq!(units.len(), 1);
    assert!(units[0].1.contains("@__vero_c_invoke_"));
    for (opt, mode) in [
        (0, O2Mode::Split),
        (1, O2Mode::Split),
        (2, O2Mode::Split),
        (2, O2Mode::ThinLto),
    ] {
        assert_eq!(build_app(dir.path(), opt, mode), b"42\n");
    }
}

pub(super) fn specialize_package(root: &Path) -> crate::lower::NativeProgram {
    let graph = crate::pkg::load(
        root,
        None,
        None,
        crate::pkg::Target::host(),
        crate::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = SourceMap::default();
    let hir = crate::hir::build(&graph, &mut sources).unwrap();
    crate::lower::specialize(&crate::checked::check_package(&hir, &graph).unwrap()).unwrap()
}

fn symbols(root: &Path) -> Vec<(crate::mir::StableBodyKey, String)> {
    let native = specialize_package(root);
    let mut keys = native
        .mir
        .host_functions
        .iter()
        .map(|id| {
            let key = native.mir.functions[id].0.stable_key.clone();
            let hash = key.symbol_hash();
            (key, hash)
        })
        .collect::<Vec<_>>();
    keys.sort();
    keys
}

#[test]
fn signature_symbols_ignore_lending_spans_and_trait_indices() {
    let source = r#"trait Read { fn get(self) -> int }
struct Cell { n: int }
impl Read for Cell { fn get(self) -> int { return self.n } }
fn read[T: Read](x: T) -> int { return x.get() }
trait Feed { fn next(mut self) -> Str from self }
view struct Words { route: Str }
impl Feed for Words { fn next(mut self) -> Str from self { return self.route } }
fn words(route: Str) -> Words from value route lends(next from value route) { return Words { route } }
fn extract(take q: Words lends(next from value q)) -> Str from value q { return q.route }
fn apply(e: (take x: Words lends(next from value x)) -> Str from value x, take q: Words lends(next from value q)) -> Str from value q { return e(take q) }
fn main() { drop(read(Cell { n: 1 })); drop(apply(extract, words("ok"))) }"#;
    let dir = optimized_package(source, "");
    let before = symbols(dir.path());
    for name in ["read", "apply"] {
        assert!(before.iter().any(|(k, _)| k.owner_name == name));
    }
    for prefix in ["# shifted\n\n", "trait Earlier { fn unrelated(self) }\n"] {
        fs::write(dir.path().join("src/main.vro"), format!("{prefix}{source}")).unwrap();
        assert_eq!(before, symbols(dir.path()));
    }
}

#[test]
fn unrelated_closures_and_reordered_specializations_preserve_helpers() {
    let source = r#"import .helper.apply
@derive(Equal)
struct Pair[T] { n: T }
fn first() -> int { return 1 }
fn later() -> int { return apply(1, |x| x + 1) }
fn same[T: Equal](a: Pair[T], b: Pair[T]) -> bool { return a == b }
fn main() {
    drop(first()); drop(later())
    drop(same(Pair { n: 1 }, Pair { n: 2 }))
    drop(same(Pair { n: true }, Pair { n: false }))
}"#;
    let dir = optimized_package(
        source,
        "pub fn apply(x: int, f: (int) -> int) -> int { return f(x) }",
    );
    let selected = || {
        symbols(dir.path())
            .into_iter()
            .filter(|(k, _)| k.owner_name == "later::closure@0" || k.owner_name == "__derive_eq")
            .collect::<Vec<_>>()
    };
    let before = selected();
    assert!(
        before
            .iter()
            .any(|(k, _)| k.owner_name == "later::closure@0")
    );
    assert!(
        before
            .iter()
            .filter(|(k, _)| k.owner_name == "__derive_eq")
            .count()
            >= 2
    );
    assert!(before.windows(2).all(|pair| pair[0].1 != pair[1].1));
    let mut lines: Vec<_> = source.lines().collect();
    let pos = lines.iter().position(|s| s.contains("drop(same")).unwrap();
    lines.swap(pos, pos + 1);
    fs::write(
        dir.path().join("src/main.vro"),
        lines
            .join("\n")
            .replace("return 1", "return apply(1, |z| z)"),
    )
    .unwrap();
    assert_eq!(before, selected());
}

#[test]
fn same_named_packages_have_distinct_route_symbols() {
    let dir = optimized_package(
        "import left.answer as a\nimport right.answer as b\nfn main() { assert(a() != b()) }",
        "",
    );
    let root = dir.path();
    fs::write(root.join("vero.toml"), "[package]\nname='app'\nentry='src'\n[dependencies]\nleft={path='left'}\nright={path='right'}\nz={path='left/.'}\n").unwrap();
    for (i, alias) in ["left", "right"].iter().enumerate() {
        let dep = root.join(alias);
        fs::create_dir_all(dep.join("src")).unwrap();
        fs::write(dep.join("vero.toml"), "[package]\nname='common'\n").unwrap();
        fs::write(
            dep.join("src/lib.vro"),
            format!("pub fn answer() -> int {{ return {i} }}"),
        )
        .unwrap();
    }
    let answers = symbols(root)
        .into_iter()
        .filter(|(k, _)| k.owner_name == "answer")
        .collect::<Vec<_>>();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0].0.module_path, "app/left::.");
    assert_eq!(answers[1].0.module_path, "app/right::.");
    assert_ne!(answers[0].1, answers[1].1);
}

#[test]
fn clean_checkouts_emit_identical_units() {
    let build = || {
        // codegen_units creates a fresh package directory on each call.
        let units = codegen_units(
            r#"import .helper.apply
struct Number { value: int }
impl Number { fn get(self) -> int { return self.value } }
fn main() { let n = Number { value: 41 }; drop(apply(n.get(), |x| x.wrapping_add(1))) }"#,
            Some("pub fn apply(x: int, f: (int) -> int) -> int { return f(x) }"),
        );
        assert!(units.len() >= 3);
        let mut symbols = std::collections::BTreeSet::new();
        let mut hashes = std::collections::BTreeMap::new();
        for (stem, ir) in units {
            if stem != "cgu_glue" {
                let hash = stem.strip_prefix("cgu_").unwrap();
                assert_eq!(hash.len(), 16);
                assert!(hash.bytes().all(|c| c.is_ascii_hexdigit()));
            }
            for suffix in ir.split("@__vero_f_").skip(1) {
                let name = suffix.split('(').next().unwrap();
                assert_eq!(name.len(), 16);
                assert!(name.bytes().all(|c| c.is_ascii_hexdigit()));
                symbols.insert(name.to_owned());
            }
            assert!(hashes.insert(stem, sha256_hex(ir.as_bytes())).is_none());
        }
        assert!(symbols.len() >= 3);
        (symbols, hashes)
    };
    assert_eq!(build(), build());
}

#[test]
fn single_file_weighted_clusters_isolate_a_growing_body() {
    let mut source = String::new();
    let mut main = String::from("fn main() {\n");
    for i in 0..24 {
        source.push_str(&format!(
            "fn subsystem{i}(seed: int) -> int {{ var x = seed; {} return x }}\n",
            "x = x.wrapping_add(1); ".repeat(180)
        ));
        main.push_str(&format!("drop(subsystem{i}({i}))\n"));
    }
    source.push_str(&main);
    source.push('}');
    let before = codegen_units(&source, None);
    let edited = source.replacen("return x", "return x.wrapping_add(2)", 1);
    let after = codegen_units(&edited, None);
    assert!(before.len() > 5);
    assert_eq!(before.len(), after.len());
    let mut total = 0;
    let mut changed = 0;
    let mut misses = 0;
    for ((stem, ir), (new_stem, new_ir)) in before.iter().zip(&after) {
        assert_eq!(stem, new_stem);
        total += new_ir.len();
        if sha256_hex(ir.as_bytes()) != sha256_hex(new_ir.as_bytes()) {
            assert_ne!(stem, "cgu_glue");
            changed += new_ir.len();
            misses += 1;
        }
    }
    eprintln!(
        "changed {changed}/{total} IR bytes ({:.2}%)",
        100.0 * changed as f64 / total as f64
    );
    assert_eq!(misses, 1);
    assert!(changed * 4 < total);

    // Adding an oversized sibling changes main's calls, not the existing
    // partitions or their names. No positional stem can pass this check.
    let extended = format!(
        "{}\nfn extra(seed: int) -> int {{ var x = seed; {} return x }}",
        source.replace("fn main() {", "fn main() { drop(extra(0));"),
        "x = x.wrapping_add(1); ".repeat(1200)
    );
    let more = codegen_units(&extended, None);
    assert_eq!(more.len(), before.len() + 1);
    for (stem, _) in &before {
        assert!(more.iter().any(|(name, _)| name == stem));
    }
}

#[test]
fn callbacks_follow_their_creator_across_a_module_split() {
    let mut source = String::from("import .helper.apply\n");
    let mut main = String::from("fn main() {\n");
    for i in 0..10 {
        source.push_str(&format!(
            "fn owner{i}(seed: int) -> int {{ var x = seed; {} return apply(x.wrapping_add(111110{i}), |y| y.wrapping_add(222220{i})) }}\n",
            "x = x.wrapping_add(1); ".repeat(160)
        ));
        main.push_str(&format!("drop(owner{i}({i}))\n"));
    }
    let units = codegen_units(
        &format!("{source}{main}}}"),
        Some("pub fn apply(x: int, f: (int) -> int) -> int { return f(x) }"),
    );
    assert!(units.len() > 3);
    for i in 0..10 {
        let (_, creator) = units
            .iter()
            .find(|(_, ir)| ir.contains(&format!("111110{i}")))
            .unwrap();
        assert!(creator.contains(&format!("222220{i}")), "owner{i}");
    }
}

#[test]
fn oversized_recursive_component_keeps_stack_helpers() {
    let work = "x = x.wrapping_add(1); ".repeat(400);
    let source = format!(
        r#"
fn borrow(mut x: int) {{ {work} x = x.wrapping_add(1234567) }}
fn left(n: int) -> int {{
    var x = n
    borrow(mut x)
    {work}
    if n == 0 {{ return x.wrapping_add(2345678) }}
    return right(n.wrapping_sub(1))
}}
fn right(n: int) -> int {{
    var x = n
    {work}
    if n == 0 {{ return x.wrapping_add(3456789) }}
    return left(n.wrapping_sub(1))
}}
fn main() {{ drop(left(2)) }}
"#
    );
    let units = codegen_units(&source, None);
    assert!(units.len() >= 3);
    let (_, ir) = units.iter().find(|(_, ir)| ir.contains("2345678")).unwrap();
    assert!(ir.contains("1234567") && ir.contains("3456789"));
    assert_eq!(ir.lines().filter(|l| l.starts_with("define ")).count(), 3);
}

#[test]
fn recursive_stack_helper_visibility_follows_optimization() {
    let dir = optimized_package(
        r#"import .helper.{step, separate}
fn next(mut x: int) { step(mut x); x = x.wrapping_add(111111) }
fn walk(n: int) -> int {
    var x = n
    next(mut x)
    if n == 0 { return x.wrapping_add(222222) }
    return walk(n.wrapping_sub(1))
}
fn main() { drop(separate(walk(2))) }"#,
        r#"pub fn step(mut x: int) { x = x.wrapping_add(333333) }
pub fn separate(x: int) -> int { return x.wrapping_add(444444) }"#,
    );
    let root = dir.path();
    let runtime = Sysroot::discover().unwrap();
    for profile in [None, Some(&runtime)] {
        let units = split_units(root, &root.join("src/main.vro"), profile);
        let (_, walk) = units.iter().find(|(_, ir)| ir.contains("222222")).unwrap();
        assert!(walk.contains("111111"));
        assert_eq!(walk.contains("333333"), profile.is_some());
    }
}

#[test]
fn native_edits_reuse_untouched_objects_at_both_split_levels() {
    for opt in [0, 1] {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/helper")).unwrap();
        fs::write(
            root.join("vero.toml"),
            "[package]\nname='reuse'\nentry='src'\n",
        )
        .unwrap();
        fs::write(
            root.join("src/main.vro"),
            "import .helper.answer\nfn main() { print(answer(40))? }\n",
        )
        .unwrap();
        let compiler = NativeOptions::new(opt);
        let build = |n| {
            // Keep this multi-block helper out of O1's scalar leaf imports.
            fs::write(
                root.join("src/helper/lib.vro"),
                format!("pub fn answer(x: int) -> int {{ if x == 0 {{ return 0 }}; return x.wrapping_add({n}) }}\n"),
            )
            .unwrap();
            let target = crate::pkg::Target::host();
            let graph =
                crate::pkg::load(root, None, None, target, crate::pkg::Mode::Compile).unwrap();
            let cache = crate::cache::Cache::open(&graph, target).unwrap();
            let mut sources = SourceMap::default();
            let hir = crate::hir::build(&graph, &mut sources).unwrap();
            let checked = crate::checked::check_package(&hir, &graph).unwrap();
            let native = cache.native(&compiler, false, &hir, &sources).unwrap();
            let output = root.join("app");
            build_with_artifact(&checked, &sources, &[], &output, &compiler, Some(&native))
                .unwrap();
            let run = Command::new(output).output().unwrap();
            assert!(run.status.success(), "{run:?}");
            assert_eq!(run.stdout, format!("{}\n", 40 + n).as_bytes());
        };
        build(1);
        let objects = || {
            fs::read_dir(root.join(".vero-cache/v1/cgu"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "o"))
                .collect::<Vec<_>>()
        };
        let original = objects();
        assert!(original.len() >= 3);
        // Lookups touch cached objects; the stale helper alone stays cold.
        for path in &original {
            fs::File::open(path)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH)
                .unwrap();
        }
        build(2);
        assert_eq!(objects().len(), original.len() + 1, "O{opt}");
        let cold = original
            .iter()
            .filter(|p| fs::metadata(p).unwrap().modified().unwrap() == SystemTime::UNIX_EPOCH)
            .count();
        assert_eq!(cold, 1, "O{opt}");
    }
}

fn optimized_app(root: &Path, mode: O2Mode) -> Vec<u8> {
    build_app(root, 2, mode)
}

fn build_app(root: &Path, opt: u8, mode: O2Mode) -> Vec<u8> {
    let target = crate::pkg::Target::host();
    let graph = crate::pkg::load(root, None, None, target, crate::pkg::Mode::Compile).unwrap();
    let cache = crate::cache::Cache::open(&graph, target).unwrap();
    let mut sources = SourceMap::default();
    let hir = crate::hir::build(&graph, &mut sources).unwrap();
    let checked = crate::checked::check_package(&hir, &graph).unwrap();
    let mut compiler = NativeOptions::new(opt);
    compiler.o2_mode = mode;
    let native = cache.native(&compiler, false, &hir, &sources).unwrap();
    let output = root.join("app");
    // Every call changes either source or mode. The CLI's pre-check fast
    // path must miss on that change and hit after the new build.
    assert!(!native.restore(true, &output));
    build_with_artifact(&checked, &sources, &[], &output, &compiler, Some(&native)).unwrap();
    assert!(native.restore(true, &output));
    let run = Command::new(output).output().unwrap();
    assert!(
        run.status.success() && run.stderr.is_empty(),
        "{mode:?}: {run:?}"
    );
    run.stdout
}

pub(super) fn optimized_package(main: &str, helper: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='optimized'\nentry='src'\n",
    )
    .unwrap();
    fs::write(root.join("src/main.vro"), main).unwrap();
    fs::write(root.join("src/helper/lib.vro"), helper).unwrap();
    dir
}

#[test]
fn thinlto_reimports_changed_getter_but_reuses_consumer_for_private_edit() {
    let helper = "pub fn getter() -> int { return 12345 }\nfn private_value() -> int { return 67890 }\npub fn other() -> int { return private_value() }\n";
    let dir = optimized_package(
        "import .helper.other\nimport .consumer.consume\nfn main() { print(consume())?; print(other())? }\n",
        helper,
    );
    let root = dir.path();
    fs::create_dir(root.join("src/consumer")).unwrap();
    fs::write(
        root.join("src/consumer/lib.vro"),
        "import ..helper.getter\npub fn consume() -> int { return getter().wrapping_add(17) }\n",
    )
    .unwrap();
    let build = || optimized_app(root, O2Mode::ThinLto);
    assert_eq!(build(), b"12362\n67890\n");
    let tools = Tools::discover().unwrap();
    let cgu = root.join(".vero-cache/v1/cgu");
    let files = |dir: &Path| {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file())
            .collect::<Vec<_>>()
    };
    let bitcode = files(&cgu);
    let (bc, symbol) = bitcode
        .iter()
        .find_map(|path| {
            let out = execute(
                tools.command("llvm-dis").arg(path).args(["-o", "-"]),
                "disassembler",
            )
            .unwrap();
            let ir = String::from_utf8(out.stdout).unwrap();
            if !ir
                .lines()
                .any(|l| l.contains("add i64") && l.ends_with(", 17"))
            {
                return None;
            }
            assert!(ir.contains("call i64 @__vero_f_") && !ir.contains("ret i64 12345"));
            let def = ir.lines().find(|l| l.starts_with("define ")).unwrap();
            Some((
                path,
                def.split_once('@')
                    .unwrap()
                    .1
                    .split_once('(')
                    .unwrap()
                    .0
                    .to_owned(),
            ))
        })
        .expect("consumer with a cross-module call");
    let objects = || {
        files(&cgu.join("thinlto"))
            .into_iter()
            .filter(|path| {
                let out = execute(tools.command("llvm-nm").arg(path), "object symbols").unwrap();
                let nm = String::from_utf8(out.stdout).unwrap();
                if !nm
                    .lines()
                    .any(|l| l.contains(" T ") && l.ends_with(&symbol))
                {
                    return false;
                }
                // The call in the cached summary must actually have been inlined.
                assert!(
                    !nm.lines()
                        .any(|l| l.contains(" U ") && l.contains("__vero_f_"))
                );
                true
            })
            .collect::<Vec<_>>()
    };
    let first = objects();
    assert_eq!(first.len(), 1);
    let edit = |text: &str| {
        fs::File::open(bc)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        fs::write(root.join("src/helper/lib.vro"), text).unwrap();
        let stdout = build();
        assert_ne!(
            fs::metadata(bc).unwrap().modified().unwrap(),
            SystemTime::UNIX_EPOCH
        );
        stdout
    };
    let changed = helper.replace("12345", "12346");
    assert_eq!(edit(&changed), b"12363\n67890\n");
    assert_eq!(files(&cgu).len(), bitcode.len() + 1);
    let second = objects();
    assert_eq!(second.len(), 2);
    let current = second.iter().find(|p| !first.contains(p)).unwrap();
    assert_ne!(fs::read(current).unwrap(), fs::read(&first[0]).unwrap());
    let original = fs::metadata(current).unwrap().modified().unwrap();
    fs::File::open(current)
        .unwrap()
        .set_times(fs::FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
        .unwrap();
    assert_eq!(edit(&changed.replace("67890", "67891")), b"12363\n67891\n");
    let hit = fs::metadata(current).unwrap();
    assert_eq!(hit.modified().unwrap(), original);
    assert_ne!(hit.accessed().unwrap(), SystemTime::UNIX_EPOCH);
    assert_eq!(files(&cgu).len(), bitcode.len() + 2);
    assert_eq!(objects().len(), 2);
}

#[test]
fn optimized_modes_agree_on_runtime_tasks_and_erased_dispatch() {
    let dir = optimized_package(
        r#"import .helper.apply
trait Read { fn get(self) -> int }
struct Cell { x: int }
impl Read for Cell { fn get(self) -> int { return self.x } }
fn read(x: dyn Read) -> int { return x.get() }
fn main() {
    var words = List.[Text].new()
    words.push(text("answer")?)?
    var counts = Map.[int, int].new()
    counts.insert(1, int.parse("40")?)?
    let Some(n) = counts.get(1) else { trap() }
    let owner: Box[dyn Read] = Box.new(Cell { x: n })?
    let base = read(owner)
    scope jobs {
        let pending = jobs.spawn(|| apply(base, |x| x + 2))?
        let result = (take pending).join()
        print(words[0].str())?
        print(result)?
    }
}"#,
        "pub fn apply(x: int, f: (int) -> int) -> int { return f(x) }\n",
    );
    for mode in [O2Mode::Whole, O2Mode::Split, O2Mode::ThinLto] {
        assert_eq!(optimized_app(dir.path(), mode), b"answer\n42\n");
    }
    assert!(dir.path().join(".vero-cache/v1/cgu/thinlto").is_dir());
}

#[test]
fn only_argv_consumers_initialize_the_entry_arguments() {
    for (expr, argv) in [
        ("env.current_dir()?", false),
        ("env.temp_dir()?", false),
        ("env.args().len()", true),
    ] {
        let source = format!("import std.env\nfn main() {{ drop({expr}) }}");
        let units = codegen_units(&source, None);
        assert_eq!(
            units
                .iter()
                .any(|(_, ir)| ir.contains("call void @__vero_env_init(")),
            argv,
            "{expr}"
        );
    }
    assert!(!consumes_argv("__vero_env_get_var"));
    assert!(consumes_argv("__vero_env_get"));
}

#[test]
fn standalone_flags_match_llvm_min_and_preserve_metadata() {
    let flags = [
        r#"!{i32 8, !"PIC Level", i32 2}"#,
        r#"!{i32 2, !"RtLibUseGOT", i32 1}"#,
        r#"!{i32 7, !"uwtable", i32 2}"#,
    ]
    .map(str::to_owned);
    let ir = "declare void @__vero_parse_int()\n!0 = !{i32 42}\n";
    let mut merged = ir.to_owned();
    append_flags(&mut merged, &flags);
    assert!(merged.starts_with(ir));
    assert!(merged.contains(r#"!1 = !{i32 8, !"PIC Level", i32 2}"#));
    assert!(merged.contains(r#"!2 = !{i32 2, !"RtLibUseGOT", i32 1}"#));
    assert!(merged.contains(r#"!3 = !{i32 7, !"uwtable", i32 2}"#));
}

#[test]
fn imported_parse_int_has_a_local_guid_per_unit() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let sysroot = Sysroot::discover().unwrap();
    let ir = format!(
        r#"target datalayout = "{}"
target triple = "{}"
declare i32 @__vero_parse_int(ptr, i64, i64, i64, i32, ptr)
define i32 @caller(ptr %p, ptr %out) {{
  %r = call i32 @__vero_parse_int(ptr %p, i64 1, i64 10, i64 42, i32 0, ptr %out)
  ret i32 %r
}}
"#,
        sysroot.data_layout(),
        sysroot.triple()
    );
    let runtime = sysroot.select([ir.as_str()], 2, false).unwrap();
    let guid = |stem: &str, thin: bool| {
        let path = dir.path().join(format!("{stem}.ll"));
        let input = runtime
            .prepare_ir(
                &path,
                &ir,
                2,
                false,
                &mut runtime.tools.command("clang"),
                thin.then_some(stem),
            )
            .unwrap();
        let bc = path.with_extension("bc");
        if thin {
            execute(
                runtime
                    .tools
                    .command("opt")
                    .arg("--module-summary")
                    .arg(input)
                    .arg("-o")
                    .arg(&bc),
                "summary",
            )
            .unwrap();
        } else {
            assert_eq!(input, bc);
        }
        let output = execute(
            runtime.tools.command("llvm-dis").arg(bc).args(["-o", "-"]),
            "disassemble",
        )
        .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let line = text
            .lines()
            .find(|l| l.contains("gv: (name: \"__vero_parse_int\", summaries:"))
            .unwrap();
        assert!(line.contains("linkage: internal"), "{line}");
        line.split_once("guid = ")
            .unwrap()
            .1
            .parse::<u64>()
            .unwrap()
    };
    for thin in [false, true] {
        assert_ne!(guid("left", thin), guid("right", thin));
    }
}

#[test]
fn target_flags_survive_every_hot_import_profile() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let sysroot = Sysroot::discover().unwrap();
    let path = dir.path().join("profile.ll");
    for opt in 0..=3 {
        for hot in [false, true] {
            let body = if hot {
                "%r = call i32 @__vero_compare_bytes(ptr null, i64 0, ptr null, i64 0)\nret i32 %r"
            } else {
                "ret i32 0"
            };
            let ir = format!(
                r#"target datalayout = "{}"
target triple = "{}"
declare i32 @__vero_compare_bytes(ptr, i64, ptr, i64)
declare i32 @__vero_parse_int(ptr, i64, ptr)
define i32 @caller() {{
{body}
}}
!llvm.module.flags = !{{!0, !1}}
!0 = !{{i32 2, !"Debug Info Version", i32 3}}
!1 = !{{i32 8, !"PIC Level", i32 2}}
"#,
                sysroot.data_layout(),
                sysroot.triple()
            );
            fs::write(&path, &ir).unwrap();
            let runtime = sysroot.select([ir.as_str()], opt, false).unwrap();
            let input = runtime
                .prepare_ir(
                    &path,
                    &ir,
                    opt,
                    false,
                    &mut runtime.tools.command("clang"),
                    None,
                )
                .unwrap();
            // Inspect the stored summary, not one regenerated by opt.
            let mut reader = if input.extension().unwrap() == "bc" {
                runtime.tools.command("llvm-dis")
            } else {
                let mut cmd = runtime.tools.command("opt");
                cmd.arg("-S");
                cmd
            };
            let out = reader.arg(input).args(["-o", "-"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            let text = String::from_utf8(out.stdout).unwrap();
            assert_eq!(text.matches("PIC Level").count(), 1);
            assert!(text.contains(r#"!"PIC Level", i32 2"#));
            assert!(text.contains("Debug Info Version"));
            for flag in runtime.flags {
                assert_eq!(text.matches(flag).count(), 1, "O{opt}: {flag}");
            }
            let imports: Vec<_> = text
                .lines()
                .filter(|line| line.starts_with("define ") && !line.contains("@caller("))
                .collect();
            // compare_bytes is a leaf: even a declaration of parse_int
            // must not bring in its definition or any private helpers.
            assert_eq!(
                imports.len(),
                usize::from(hot && opt > 0),
                "O{opt}: {imports:?}"
            );
            if let [root] = imports.as_slice() {
                assert!(root.contains("@__vero_compare_bytes("));
                assert!(root.starts_with(if opt == 1 {
                    "define available_externally "
                } else {
                    "define internal "
                }));
            }
            assert_eq!(text.contains(" = module: ("), hot && opt == 2);
            if hot && opt == 2 {
                assert!(text.contains("gv: (name: \"__vero_compare_bytes\", summaries:"));
                assert!(!text.contains("gv: (name: \"__vero_parse_int\", summaries:"));
            }
        }
    }
}

#[test]
fn ledger_imports_getters_and_links_only_hot_units() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for file in [
        "vero.toml",
        "src/lib.vro",
        "src/main/main.vro",
        "src/model/lib.vro",
        "src/store/lib.vro",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(Path::new("examples/ledger").join(file), path).unwrap();
    }
    let runtime = Sysroot::discover().unwrap();
    let units = || split_units(root, &root.join("src/main/main.vro"), Some(&runtime));
    let before = units();
    let model = root.join("src/model/lib.vro");
    let edited = fs::read_to_string(&model)
        .unwrap()
        .replace("return self.cents", "return self.cents.wrapping_add(1)");
    fs::write(model, edited).unwrap();
    let after = units();
    // Entry.cents is the model unit's only pointer-to-i64 getter.
    let symbol = before
        .iter()
        .find(|(_, ir)| {
            ir.lines()
                .any(|line| line.contains("call ") && line.contains("@__vero_parse_int("))
        })
        .unwrap()
        .1
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("define i64 @")?
                .strip_suffix("(ptr %arg0) {")
        })
        .unwrap();
    let mut callers = 0;
    let mut linked = 0;
    let mut parsed = false;
    for (stem, ir) in &before {
        let runtime = runtime.select([ir.as_str()], 1, false).unwrap();
        compile_cgu_object(&runtime, stem, ir, root, 1, false).unwrap();
        let inline = root.join(format!("{stem}.inline.ll"));
        let input = if inline.exists() {
            linked += 1;
            inline
        } else {
            root.join(format!("{stem}.ll"))
        };
        let parse = ir
            .lines()
            .any(|line| line.contains("call ") && line.contains("@__vero_parse_int("));
        if parse {
            parsed = true;
            assert!(input.ends_with(format!("{stem}.inline.ll")));
        }
        let calls_getter = ir.contains(&format!("call i64 @{symbol}("));
        if !parse && !calls_getter {
            continue;
        }
        let output = runtime
            .tools
            .command("clang")
            .args(["-O1", "-S", "-emit-llvm", "-target", runtime.triple])
            .arg(input)
            .args(["-o", "-"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let optimized = String::from_utf8(output.stdout).unwrap();
        assert!(!optimized.contains("@__vero_parse_int("));
        if calls_getter {
            callers += 1;
            assert!(ir.contains(&format!("define available_externally i64 @{symbol}(")));
            let changed = &after.iter().find(|(name, _)| name == stem).unwrap().1;
            assert_ne!(ir, changed);
            assert!(!optimized.contains(symbol));
        }
    }
    assert!(parsed);
    assert_eq!(linked, 2);
    assert_eq!(callers, 2);
}
