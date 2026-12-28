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
        if let Some(def) = line.trim().strip_prefix("llvm.func @vero_f_")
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
        // A checked add or assertion can carry a source line in its trap.
        let symbols = |ir: &str| {
            ir.split("@vero_f_")
                .skip(1)
                .map(|s| s.split('(').next().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(symbols(ir), symbols(new_ir));
    }
    assert_eq!(before.len(), after.len());
}

#[test]
fn standalone_flags_match_llvm_min_and_preserve_metadata() {
    let flags = runtime_flags(
        r#"
!llvm.module.flags = !{!7, !8, !9}
!7 = !{i32 8, !"PIC Level", i32 2}
!8 = !{i32 2, !"RtLibUseGOT", i32 1}
!9 = !{i32 7, !"uwtable", i32 2}
"#,
    )
    .unwrap();
    let ir = "declare void @__vero_parse_int()\n!0 = !{i32 42}\n";
    let merged = standalone_ir(ir, &flags).unwrap();
    assert!(merged.starts_with(ir));
    assert!(merged.contains(r#"!1 = !{i32 8, !"PIC Level", i32 0}"#));
    assert!(merged.contains(r#"!2 = !{i32 2, !"RtLibUseGOT", i32 1}"#));
    assert!(merged.contains(r#"!3 = !{i32 7, !"uwtable", i32 2}"#));
    assert!(standalone_ir(&merged, &flags).is_none());
    for root in HOT_ROOTS.split(',') {
        assert!(standalone_ir(&format!("call void @{root}()"), &flags).is_none());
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
    let runtime = prepare_runtime(include_str!("runtime.rs")).unwrap();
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
        .find(|(_, ir)| ir.contains("llvm.call @__vero_parse_int("))
        .unwrap()
        .1
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("llvm.func @")?
                .strip_suffix("(%arg0: !llvm.ptr) -> i64 {")
        })
        .unwrap();
    let mut callers = 0;
    let mut linked = 0;
    let mut parsed = false;
    for (stem, ir) in &before {
        compile_cgu_object(&runtime, stem, ir, root, 1).unwrap();
        let bc = root.join(format!("{stem}.bc"));
        let input = if bc.exists() {
            linked += 1;
            bc
        } else {
            root.join(format!("{stem}.ll"))
        };
        let parse = ir.contains("llvm.call @__vero_parse_int(");
        if parse {
            parsed = true;
            assert_eq!(input.extension().unwrap(), "bc");
        }
        let calls_getter = ir.contains(&format!("llvm.call @{symbol}("));
        if !parse && !calls_getter {
            continue;
        }
        let output = runtime
            .tools
            .command("clang")
            .args(["-O1", "-S", "-emit-llvm", "-target", runtime.triple()])
            .arg(input)
            .args(["-o", "-"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let optimized = String::from_utf8(output.stdout).unwrap();
        assert!(!optimized.contains("@__vero_parse_int("));
        if calls_getter {
            callers += 1;
            assert!(ir.contains(&format!("llvm.func available_externally @{symbol}(")));
            let changed = &after.iter().find(|(name, _)| name == stem).unwrap().1;
            assert_ne!(ir, changed);
            assert!(!optimized.contains(symbol));
        }
    }
    assert!(parsed);
    assert_eq!(linked, 2);
    assert_eq!(callers, 2);
}
