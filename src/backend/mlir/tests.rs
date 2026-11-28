use super::{Emitter, Instances, Module, Ownership, Ty, Types, emit};

#[test]
fn cleanup_free_type_dags_have_constant_native_ownership_metadata() {
    let mut source = "struct D0{};".to_string();
    for level in 1..=8 {
        source.push_str(&format!(
            "struct D{level}{{left:D{},right:D{}}};",
            level - 1,
            level - 1
        ));
    }
    source.push_str("fn f(value:D8)->void{()};fn main()->i64{let pointer=f;0}");
    let graph = crate::load::memory(&source).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let instances = Instances::build(&program).unwrap();
    let mut module = Module {
        program: &program,
        instances: &instances,
        sources: &graph.sources,
        locations: Default::default(),
        types: Types::checked(&program, &instances).unwrap(),
        globals: String::new(),
        literals: 0,
        pointer_entries: Default::default(),
        variant_entries: Default::default(),
    };
    let mut emitter = Emitter::new(&mut module, Ty::Unit);
    let ty = &program.signatures[0].params[0].ty;
    assert!(matches!(emitter.ownership(ty), Ownership::Trivial));
    assert!(
        !emitter.entry.contains("llvm.alloca"),
        "no cleanup flags for cleanup-free storage"
    );
}

#[test]
fn byte_bulk_append_uses_one_runtime_copy_boundary() {
    let graph = crate::load::memory(
        "fn main() -> i64 { var b = Bytes.new(); b.extend_from_slice(b\"abc\") catch _ => { return 1 }; 0 }",
    ).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "arm64-apple-macosx", "").unwrap();
    assert_eq!(text.matches("llvm.call @k_rt_bytes_try_extend(").count(), 1);
    assert!(!text.contains("llvm.call @k_rt_bytes_try_push("));
}

#[test]
fn byte_single_push_uses_one_runtime_boundary() {
    let graph = crate::load::memory(
        "fn main() -> i64 { var b = Bytes.new(); b.push(65) catch _ => { return 1 }; 0 }",
    )
    .unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "arm64-apple-macosx", "").unwrap();
    assert_eq!(text.matches("llvm.call @k_rt_bytes_try_push(").count(), 1);
    assert!(!text.contains("llvm.call @k_rt_bytes_try_reserve("));
}

#[test]
fn split_bounds_dominate_offset_and_child_pointer_without_element_effects() {
    let graph = crate::load::memory(
        "fn split(data:mut Slice[(u8,i64)],mid:int)->(mut Slice[(u8,i64)],mut Slice[(u8,i64)]){data.split_at_mut(mid)}\nfn main()->i64{let f=split;0}",
    ).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "arm64-apple-macosx", "").unwrap();
    let function = text
        .split("llvm.func internal @k_fn_")
        .find(|function| function.contains("arith.cmpi ugt"))
        .unwrap()
        .split("\n  }\n")
        .next()
        .unwrap();
    let bounds = function.find("arith.cmpi ugt").unwrap();
    let trap = function.find("llvm.call @k_rt_trap").unwrap();
    let scale = function.find("arith.muli").unwrap();
    let child = function[scale..].find("llvm.getelementptr").unwrap() + scale;
    assert!(bounds < trap && trap < scale && scale < child, "{function}");
    assert!(function[bounds..scale].contains("cf.cond_br"), "{function}");
    assert!(
        function[bounds..scale].contains("llvm.unreachable"),
        "{function}"
    );
    for effect in ["@k_rt_list", "@k_drop_", "inbounds", "llvm.intr.memcpy"] {
        assert!(!function.contains(effect), "{function}");
    }
}

#[test]
fn function_values_emit_addresses_and_real_indirect_calls() {
    let graph = crate::load::memory(
        "fn id[T](x:T)->T{x}\nfn apply(f:fnptr(i64)->i64,x:i64)->i64{f(x)}\nfn main()->i64{apply(id[i64],7)}",
    ).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "arm64-apple-macosx", "").unwrap();
    assert!(text.contains("llvm.mlir.addressof @k_fp_"), "{text}");
    assert!(
        text.lines().any(|line| line.contains("llvm.call %")
            && line
                .contains(": !llvm.ptr, (!llvm.ptr, !llvm.ptr, i64) -> !llvm.struct<(i64, f64)>")),
        "{text}"
    );
}

#[test]
fn never_pointer_adaptation_has_no_result_dependent_hidden_argument() {
    let graph = crate::load::memory(
        "fn stop(value:ref i64)->never{loop{}}\nfn main()->i64{let callback:fnptr(ref i64)->(i64,i64,i64,i64,i64,i64,i64,i64)=stop;let _=callback(ref 73);0}",
    ).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "x86_64-unknown-linux-gnu", "").unwrap();
    assert!(
        text.lines().any(|line| line.contains("llvm.call %")
            && line.contains(
                ": !llvm.ptr, (!llvm.ptr, !llvm.ptr, !llvm.ptr) -> !llvm.struct<(i64, f64)>"
            )),
        "{text}"
    );
    let bridge = text.split("llvm.func internal @k_fp_").nth(1).unwrap();
    assert!(bridge.contains("%ctx: !llvm.ptr, %out: !llvm.ptr, %arg0: !llvm.ptr"));
    assert!(bridge.contains("llvm.call @k_fn_"));
    assert!(bridge.contains("llvm.unreachable"));
    assert!(!bridge.contains("llvm.store"));
    assert!(!bridge.contains("sret"));
}
