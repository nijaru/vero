use super::emit;

#[test]
fn function_values_emit_addresses_and_real_indirect_calls() {
    let graph = crate::load::memory(
        "fn id[T](x:T)->T{x}\nfn apply(f:fnptr(I64)->I64,x:I64)->I64{f(x)}\nfn main()->I64{apply(id[I64],7)}",
    ).unwrap();
    let program = crate::check::check(&graph.inputs).unwrap();
    let text = emit(&program, &graph.sources, "arm64-apple-macosx", "").unwrap();
    assert!(text.contains("llvm.mlir.addressof @k_fn_"), "{text}");
    assert!(
        text.lines().any(|line| line.contains("llvm.call %")
            && line.contains(": !llvm.ptr, (!llvm.ptr, i64) -> i64")),
        "{text}"
    );
}
