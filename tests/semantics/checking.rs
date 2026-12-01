use vero::check_source;

fn rejects(source: &str, code: &str) {
    let error = match check_source(source) {
        Ok(_) => panic!("invalid program was accepted: {source}"),
        Err(error) => error,
    };
    assert_eq!(error.code, code, "{}\n{source}", error.message);
    assert!(error.span.start <= error.span.end && error.span.end <= source.len());
}

#[test]
fn scalar_names_are_lowercase_reserved_and_case_sensitive() {
    for (primitive, obsolete) in [
        ("i8", "I8"),
        ("i16", "I16"),
        ("i32", "I32"),
        ("i64", "I64"),
        ("u8", "U8"),
        ("u16", "U16"),
        ("u32", "U32"),
        ("u64", "U64"),
        ("f32", "F32"),
        ("f64", "F64"),
        ("bool", "Bool"),
        ("never", "Never"),
    ] {
        let source = format!("fn accept(value:{primitive}){{}}");
        check_source(&source).unwrap();
        rejects(&format!("type {primitive}=int"), "N001");

        let source = format!("fn accept(value:{obsolete}){{}}");
        let error = check_source(&source)
            .err()
            .expect("not a primitive spelling");
        assert!(error.message.contains(obsolete), "{}", error.message);
        check_source(&format!("type {obsolete}=int\n{source}")).unwrap();
    }
    let source = "fn main()->i64{I64.from(1)}";
    let error = check_source(source)
        .err()
        .expect("not a primitive qualifier");
    assert!(error.message.contains("I64"), "{}", error.message);
    check_source("type Byte=u8\nfn main()->i64{i64.from(Byte.MIN)}").unwrap();
}

#[test]
fn modular_bit_methods_preserve_scalar_types_and_normal_argument_checks() {
    for method in [
        "wrapping_shl",
        "wrapping_shr",
        "rotate_left",
        "rotate_right",
    ] {
        check_source(&format!(
            "fn f(x:ref i64)->i64{{x.{method}(9223372036854775807)}}\nfn main()->i64{{0}}"
        ))
        .unwrap();
        check_source(&format!("fn main()->i64{{loop {{}}.{method}(1)}}")).unwrap();
        for (expression, code) in [
            (format!("(1).{method}(true)"), "T001"),
            (format!("true.{method}(1)"), "T001"),
            (format!("(1).{method}()"), "T001"),
            (format!("(1).{method}(1,2)"), "T001"),
            (format!("loop {{}}.{method}(true)"), "T001"),
        ] {
            let Err(error) = check_source(&format!("fn main()->i64{{{expression}}}")) else {
                panic!("accepted {expression}")
            };
            assert_eq!(error.code, code, "{expression}: {}", error.message);
        }
    }
    let Err(error) =
        check_source("fn main()->i64{var x=1;let p=mut x;let n=x.rotate_left(1);deref p+n}")
    else {
        panic!("accepted conflicting receiver read")
    };
    assert_eq!(error.code, "B002", "{}", error.message);
    for method in [
        "saturating_shl",
        "saturating_shr",
        "try_rotate_left",
        "wrapping_rem",
    ] {
        let Err(error) = check_source(&format!("fn main()->i64{{(1).{method}(1)}}")) else {
            panic!("accepted {method}")
        };
        assert_eq!(error.code, "N002", "{method}: {}", error.message);
    }
}

#[test]
fn fallible_integer_operations_preserve_typed_errors_and_result_obligations() {
    for expression in [
        "(9223372036854775807).try_add(1)",
        "(-9223372036854775808).try_sub(1)",
        "(-9223372036854775808).try_mul(-1)",
        "(-9223372036854775808).try_div(-1)",
        "(-9223372036854775808).try_rem(-1)",
        "(-9223372036854775808).try_neg()",
        "(1).try_shl(-1)",
        "(1).try_shr(64)",
        "loop {}.try_add(1)",
        "(1).try_add(loop {})",
    ] {
        check_source(&format!(
            "fn calculate()->Result[i64,NumericError]{{{expression}}}\nfn main()->i64{{0}}"
        ))
        .unwrap_or_else(|error| panic!("{expression}: {} {}", error.code, error.message));
    }
    check_source(
        r#"
        type Fault=NumericError
        type Answer=Result[i64,Fault]
        fn forward(x:i64)->Answer {Ok(x.try_neg()?)}
        fn classify(error:Fault)->i64 {
            match error {
                Fault.Overflow=>{0}, Fault.ZeroDivisor=>{1}, Fault.OutOfRange=>{2},
                Fault.InvalidShift=>{3}, Fault.Inexact=>{4}
            }
        }
        fn main()->i64 {classify(NumericError.Inexact)}
    "#,
    )
    .unwrap();
    for (source, code) in [
        ("fn main()->i64{(1).try_add(2)}", "T001"),
        (
            "fn main()->Result[i64,IoError]{Ok((1).try_add(2)?)}",
            "T001",
        ),
        ("fn main()->i64{(1).try_add(2);0}", "T003"),
        ("fn main()->i64{let _=(1).try_add(true);0}", "T001"),
        (
            "fn f()->Result[i64,NumericError]{loop {}.try_add(true)}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f()->Result[i64,NumericError]{(1).try_neg(2)}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f()->Result[i64,NumericError]{(1).try_shl()}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f()->Result[i64,NumericError]{true.try_add(1)}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f(e:NumericError)->i64{match e{NumericError.Overflow=>{0}}}\nfn main()->i64{0}",
            "T004",
        ),
        ("fn main()->i64{let _=NumericError.Open;0}", "N002"),
        ("fn main()->i64{let _:NumericError=IoError.Open;0}", "T001"),
        ("type NumericError=i64\nfn main()->i64{0}", "N001"),
    ] {
        let Err(error) = check_source(source) else {
            panic!("accepted {source}");
        };
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
}

#[test]
fn integer_arithmetic_methods_use_explicit_policies_and_ordinary_reads() {
    for policy in ["wrapping", "saturating"] {
        for expression in [
            format!("(9223372036854775807).{policy}_add(1)"),
            format!("(-9223372036854775808).{policy}_sub(1)"),
            format!("(-9223372036854775808).{policy}_mul(-1)"),
            format!("(-9223372036854775808).{policy}_div(-1)"),
            format!("(-9223372036854775808).{policy}_neg()"),
            format!("(1).{policy}_div(0)"),
            format!("loop {{}}.{policy}_neg()"),
            format!("(1).{policy}_add(loop {{}})"),
        ] {
            check_source(&format!("fn main()->i64{{{expression}}}"))
                .unwrap_or_else(|error| panic!("{expression}: {} {}", error.code, error.message));
        }
        for expression in [
            format!("true.{policy}_neg()"),
            format!("Bytes.new().{policy}_add(1)"),
            format!("(1).{policy}_add(true)"),
            format!("(1).{policy}_add()"),
            format!("(1).{policy}_neg(1)"),
            format!("loop {{}}.{policy}_add(true)"),
        ] {
            let Err(error) = check_source(&format!("fn main()->i64{{{expression}}}")) else {
                panic!("accepted {expression}");
            };
            assert_eq!(error.code, "T001", "{expression}");
        }
        for source in [
            format!(
                "fn main()->i64{{var x=1; let r=mut x; let answer=x.{policy}_add(1); deref r=2; answer}}"
            ),
            format!(
                "fn main()->i64{{var x=1; let parent=mut x; let child=mut deref parent; let answer=parent.{policy}_neg(); deref child=2; answer}}"
            ),
        ] {
            let Err(error) = check_source(&source) else {
                panic!("accepted conflicting read: {source}");
            };
            assert_eq!(error.code, "B002", "{source}: {}", error.message);
        }
    }
    check_source("type Count=i64\nfn read[origin a](x:ref[a] Count)->i64{x.wrapping_add(1)}\nfn main()->i64{var x=7; x.saturating_add({x=9;1})}").unwrap();
}

#[test]
fn integer_literal_ranges_follow_radix_and_parenthesized_negation() {
    // Mathematical zero still cannot make an unsigned unary operation valid.
    for literal in ["-0", "-(0)", "-0x0", "-0b0"] {
        rejects(&format!("fn main()->i64{{let n:u8={literal};0}}"), "T001");
    }
    for literal in [
        "0x7fff_ffff_ffff_ffff",
        "-0x8000_0000_0000_0000",
        "-(9_223_372_036_854_775_808)",
        "-((0x8000_0000_0000_0000))",
        "0b0111_1111",
        "-0b1000_0000",
        "-0",
    ] {
        check_source(&format!(
            "fn value()->i64{{{literal}}}\nfn main()->i64{{0}}"
        ))
        .unwrap_or_else(|error| panic!("{literal}: {} {}", error.code, error.message));
    }
    for literal in [
        "9223372036854775808",
        "-9223372036854775809",
        "0x8000_0000_0000_0000",
        "-0x8000_0000_0000_0001",
        "184467440737095516160000",
        "-(18446744073709551616)",
    ] {
        let source = format!("fn main()->i64{{{literal}}}");
        let Err(error) = check_source(&source) else {
            panic!("accepted {literal}");
        };
        assert_eq!(error.code, "T001", "{literal}");
        assert_eq!(
            error.message, "integer literal is outside the i64 range",
            "{literal}"
        );
        assert_eq!(&source[error.span.start..error.span.end], literal);
    }
}

#[test]
fn integer_bits_and_primitive_comparisons_preserve_operand_contracts() {
    for source in [
        "fn bits(x:i64,y:i64)->i64{~x & y ^ (x|y) << 1 >> 2}\nfn main()->i64{bits(1,2)}",
        "fn main()->i64{let n=7;let p=ref n;deref p & 3}",
        "type Flag=bool\nfn same(a:Flag,b:Flag)->bool{a==b}\nfn main()->i64{if same(true,false)!=true {1} else {0}}",
        "fn main()->i64{if (1<2)==true and 3|4==7 {1} else {0}}",
        "fn stop()->never{stop()}\nfn f()->never{~stop()}\nfn g()->never{stop()==false}\nfn main()->i64{0}",
        "fn main()->i64{0 & {return 7}}",
        "fn main()->i64{1<<-1}", // Count validity is a runtime check, not a source-constant exception.
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for source in [
        "fn main()->i64{true & false}",
        "fn main()->i64{1 | true}",
        "fn main()->i64{1 ^ b\"x\"}",
        "fn main()->i64{1 << false}",
        "fn main()->i64{false >> 1}",
        "fn main()->i64{~true}",
        "fn main()->i64{let n=1;1 & ref n}",
        "fn f()->bool{true==1}\nfn main()->i64{0}",
        "fn f()->bool{true<false}\nfn main()->i64{0}",
        "fn f()->bool{b\"a\"==b\"a\"}\nfn main()->i64{0}",
        "struct R{n:i64}\nfn f(r:R)->bool{r==r}\nfn main()->i64{0}",
        "fn f(p:ref i64)->bool{p==p}\nfn main()->i64{0}",
        "fn stop()->never{stop()}\nfn f()->never{stop()==Bytes.new()}\nfn main()->i64{0}",
    ] {
        rejects(source, "T001");
    }
    for expression in ["true == false == true", "1 < 2 == 3", "1 == 2 < 3"] {
        rejects(
            &format!("fn main()->i64{{if {expression} {{1}} else {{0}}}}"),
            "parse",
        );
    }
}

#[test]
fn attributes_fail_closed_in_checking_and_formatting() {
    for (attribute, code, highlighted, message) in [
        ("#[copy]", "lex", "#[", "retired"),
        ("#[must_use]", "lex", "#[", "retired"),
        ("#[", "lex", "#[", "retired"),
        ("@copy", "lex", "@copy", "unknown attribute"),
        ("@must_ues", "lex", "@must_ues", "unknown attribute"),
        ("@é", "lex", "@", "expected an ASCII attribute name"),
        ("@derive", "parse", "struct", "after @derive"),
        ("@derive()", "parse", ")", "expected a derive entry"),
        ("@derive(Copy", "parse", "struct", "after derive entry"),
        (
            "@derive(Copy, Copy)",
            "parse",
            "Copy",
            "duplicate derive entry",
        ),
        (
            "@derive(Copy) @derive(Copy)",
            "parse",
            "@derive",
            "duplicate @derive",
        ),
        ("@derive(copy)", "parse", "copy", "unknown derive entry"),
        ("@derive(Clone)", "parse", "Clone", "unknown derive entry"),
        (
            "@derive(Copy, Equal)",
            "parse",
            "Equal",
            "not implemented yet",
        ),
        (
            "@derive(Debug, Debug)",
            "parse",
            "Debug",
            "duplicate derive entry",
        ),
        ("@must_use(extra)", "parse", "(", "does not take arguments"),
    ] {
        let source = format!("# λ\r\n{attribute}\r\nstruct Plain{{}}\nfn main()->i64{{0}}");
        let error = check_source(&source).err().expect("attribute must reject");
        assert_eq!(error.code, code, "{attribute}: {}", error.message);
        assert!(
            error.message.contains(message),
            "{attribute}: {}",
            error.message
        );
        assert_eq!(&source[error.span.start..error.span.end], highlighted);
        let formatting = vero::format_source(&source).unwrap_err();
        assert_eq!(formatting.code, error.code);
        assert_eq!(formatting.span, error.span);
        assert_eq!(formatting.message, error.message);
    }
}

#[test]
fn nominal_copy_is_positive_conditional_and_independent_of_must_use() {
    for source in [
        "@derive(Copy) struct Value{n:i64}\nfn main()->i64{let a=Value{n:7};let b=a;a.n+b.n}",
        "@derive(Copy) enum Choice{Value(i64),Empty}\nfn main()->i64{let a=Choice.Value(7);let b=a;let _=a;match b{Choice.Value(n)=>{n},Choice.Empty=>{0}}}",
        "@derive(Copy) struct Hold[T]{value:T}\nfn duplicate[T:Copy](value:Hold[T])->Hold[T]{let other=value;value}\nfn main()->i64{let a=duplicate(Hold{value:7});let b=a;a.value+b.value}",
        "@derive(Copy) struct Hold[T]{value:T}\nfn main()->i64{let a=Hold{value:Bytes.new()};let b=a;let _=b;0}",
        "@derive(Copy) struct Phantom[T]{}\nfn main()->i64{let a=Phantom[Bytes]{};let b=a;let _=a;let _=b;0}",
        "@derive(Copy) struct Inner[T]{value:T}\n@derive(Copy) struct Outer[T]{inner:Inner[T]}\nfn main()->i64{let a=Outer{inner:Inner{value:7}};let b=a;a.inner.value+b.inner.value}",
        "@derive(Copy) @must_use pub struct Value{pub n:i64}\nfn main()->i64{let a=Value{n:7};let b=a;a.n+b.n}",
        "@must_use @derive(Copy) struct Value{n:i64}\nfn main()->i64{let _=Value{n:7};0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for source in [
        "struct Value{n:i64}\nfn main()->i64{let a=Value{n:7};let b=a;a.n+b.n}",
        "struct Empty{}\nfn main()->i64{let a=Empty{};let b=a;let _=a;let _=b;0}",
        "@derive(Copy) struct Hold[T]{value:T}\nfn duplicate[T](value:Hold[T])->Hold[T]{let other=value;value}\nfn main()->i64{0}",
    ] {
        rejects(source, "B001");
    }
    for fields in [
        "value:Bytes",
        "value:List[i64]",
        "value:mut[static] i64",
        "value:Plain",
        "value:Hold[Bytes]",
        "value:Result[Bytes,i64]",
    ] {
        rejects(
            &format!(
                "struct Plain{{n:i64}}\n@derive(Copy) struct Hold[T]{{value:T}}\n@derive(Copy) struct Bad{{{fields}}}\nfn main()->i64{{0}}"
            ),
            "T001",
        );
    }
    rejects(
        "@derive(Copy) struct Bad{}\nimpl Drop for Bad{fn drop(self:mut Bad)->void{}}\nfn main()->i64{0}",
        "T001",
    );
    rejects(
        "struct Hold[T]{value:T}\nfn impossible[T](value:Hold[T])->void where Hold[T]:Copy{}\nfn main()->i64{0}",
        "T001",
    );
    rejects(
        "@derive(Copy) @must_use struct Value{}\nfn main()->i64{Value{};0}",
        "T003",
    );
    rejects(
        "@derive(Copy) struct View[origin a]{value:ByteView[origin a]}\nfn main()->i64{var data=Bytes.new();let a=View{value:data.view()};let b=a;data.push(65).unwrap();i64.from(b.value.len())}",
        "B002",
    );
    for source in [
        "@derive(Copy) @derive(Copy) struct Value{}\nfn main()->i64{0}",
        "@derive(Copy) fn main()->i64{0}",
        "@derive(Copy) type Value=i64\nfn main()->i64{0}",
        "pub @derive(Copy) struct Value{}\nfn main()->i64{0}",
        "struct Value{@derive(Copy) n:i64}\nfn main()->i64{0}",
    ] {
        assert_eq!(check_source(source).err().unwrap().code, "parse");
        assert_eq!(vero::format_source(source).err().unwrap().code, "parse");
    }
}

#[test]
fn must_use_nominals_preserve_copyability_and_are_shallow() {
    for source in [
        "type Chunk=Bytes\nfn make()->Chunk{Bytes.new()}\nfn main()->i64{make();0}",
        "fn f()->i64{loop{break Bytes.new()};0}\nfn main()->i64{f()}",
        "@must_use struct Ticket{}\nfn main()->i64{let items:List[ref[static] Ticket]=List[_].new();items;0}",
        "@derive(Copy) @must_use struct Ticket{}\nfn ignore[T:Copy](value:T)->void{value;}\nfn main()->i64{ignore(Ticket{});0}",
        "@derive(Copy) @must_use\nstruct Receipt{number:i64}\nfn main()->i64{let r=Receipt{number:3};let copy=r;let Receipt{number}=copy;r.number+number}",
        "@must_use enum Ack{Ready(i64),Empty}\nfn main()->i64{let a=Ack.Ready(7);match a{Ack.Ready(n)=>{n},Ack.Empty=>{0}}}",
        "@must_use struct Ticket{}\ntype Alias=Ticket\nfn issue()->Alias{Ticket{}}\nfn main()->i64{let _=issue();0}",
        "struct Wrapper{result:Result[i64,IoError]}\nfn f()->Wrapper{Wrapper{result:Ok(3)}}\nfn main()->i64{let w=f();match w.result{Ok(n)=>{n},Err(e)=>{0}}}",
        "@must_use struct Ticket{}\nstruct Borrowed[origin a]{p:ref[a] Ticket}\nfn main()->i64{let ticket=Ticket{};Borrowed{p:ref ticket};0}",
        "# #[other] stays a comment\nstruct Plain{}\n# [other] is still a comment\nfn main()->i64{let _=b\"#[other]\";Plain{};0}",
        "@must_use enum Empty{}\nfn stop()->Empty{loop{}}\nfn main()->i64{stop()}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}\n{source}", error.message));
    }
    for source in [
        "@must_use struct Ticket{}\nfn main()->i64{Ticket{};0}",
        "@must_use struct Ticket{}\nfn id[T](value:T)->T{value}\nfn main()->i64{id(Ticket{});0}",
        "@must_use enum Ack{Ready(i64),Empty}\nfn main()->i64{Ack.Empty;0}",
        "@must_use struct Ticket{}\ntype Alias=Ticket\nfn issue()->Alias{Alias{}}\nfn main()->i64{issue();0}",
        "@must_use struct Ticket{}\nfn main()->i64{let t=Ticket{};if true{t}else{t};0}",
        "@must_use struct Ticket{}\nfn main()->i64{loop{break Ticket{}};0}",
    ] {
        rejects(source, "T003");
    }
    for (source, message) in [
        ("@must_use fn main()->i64{0}", "requires a struct or enum"),
        (
            "@must_use type Ticket=i64\nfn main()->i64{0}",
            "requires a struct or enum",
        ),
        (
            "@must_use\n@must_use struct Ticket{}\nfn main()->i64{0}",
            "duplicate @must_use",
        ),
        (
            "fn main()->i64{@must_use let x=0;x}",
            "requires a struct or enum",
        ),
        (
            "pub @must_use struct Ticket{}\nfn main()->i64{0}",
            "before pub",
        ),
        (
            "struct Ticket{@must_use n:i64}\nfn main()->i64{0}",
            "requires a struct or enum",
        ),
    ] {
        let error = check_source(source).err().expect("attribute must reject");
        assert_eq!(error.code, "parse", "{}", error.message);
        assert!(error.message.contains(message), "{}", error.message);
        assert!(vero::format_source(source).is_err());
    }
}

#[test]
fn conflicting_loans_report_the_originating_borrow() {
    let error =
        check_source("fn main()->i64{var n=0;let p=mut n;let q=mut n;deref p=1;deref q=2;n}")
            .err()
            .unwrap();
    assert_eq!(error.code, "B002");
    assert!(
        error
            .related
            .iter()
            .any(|related| related.message == "conflicting loan created here"),
        "{error:?}"
    );
}

#[test]
fn unused_values_warn_without_must_use_propagation() {
    let program = check_source("fn compute()->i64{7}\nfn main()->i64{compute();0}").unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");
    assert_eq!(
        program.warnings()[0].message,
        "unused value; bind or use it, or write `let _ =` to discard it"
    );

    let program = check_source("fn compute()->i64{7}\nfn main()->i64{let _=compute();0}").unwrap();
    assert!(program.warnings().is_empty());

    let program = check_source("fn unit()->void{}\nfn main()->i64{unit();0}").unwrap();
    assert!(program.warnings().is_empty());

    let program =
        check_source("fn ignore[T:Copy](value:T)->void{value;}\nfn main()->i64{0}").unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");

    let program = check_source(
        "struct Wrapper{result:Result[i64,IoError]}\nfn main()->i64{Wrapper{result:Ok(3)};0}",
    )
    .unwrap();
    assert_eq!(program.warnings().len(), 1);
    assert_eq!(program.warnings()[0].code, "W001");

    let error = check_source("@must_use struct Ticket{}\nfn main()->i64{Ticket{};0}")
        .err()
        .unwrap();
    assert_eq!(error.code, "T003");
}

#[test]
fn explicit_value_origins_preserve_invariance_bounds_and_complete_patterns() {
    for source in [
        "struct Row[origin a]{tag:ByteView[origin a]}\ntype Family[origin a]=Row[origin a]\nfn f[origin a](tag:ByteView[origin a])->Row[origin a]{Family[origin a]{tag:tag}}\nfn main()->i64{let row=Row[origin static]{tag:b\"A\"};let Family[origin static]{tag}=row;i64.from(tag.len())}",
        "enum Reply[origin a]{Full(ByteView[origin a]),Empty}\ntype Choice[origin a]=Reply[origin a]\nfn main()->i64{let e=Reply[origin _].Full(b\"A\");match e{Choice[origin static].Full(v)=>{i64.from(v.len())},Reply[origin static].Empty=>{0}}}",
        "enum Reply[origin a]{Full(ByteView[origin a]),Empty}\nfn main()->i64{let e=Reply[origin static].Empty;match e{Reply[origin static].Full(v)=>{i64.from(v.len())},Reply[origin _].Empty=>{0}}}",
        "type Outcome[origin a]=Result[ByteView[origin a],IoError]\nfn main()->i64{let result=Outcome[origin static].Ok(b\"A\");match result{Outcome[origin static].Ok(v)=>{i64.from(v.len())},Outcome[origin static].Err(e)=>{0}}}",
        "type Gate[origin a]=i64 where origin a:static\nfn main()->i64{Gate[origin static].from(3)}",
        "struct Token[origin a]{}\ntype Phantom[origin a]=Token[origin a]\nfn main()->i64{let token=Phantom[origin static]{};let Token[origin static]{}=token;0}",
        "struct Row[origin a]{tag:ByteView[origin a]}\nfn main()->i64{var bytes:Bytes=Bytes.new();bytes.push(65).unwrap();let row=Row[origin _]{tag:bytes.view()};let Row[origin _]{tag}=row;i64.from(tag.len())}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}\n{source}", error.message));
    }
    for (source, code) in [
        (
            "struct Row[origin a]{tag:ByteView[origin a]}\nfn main()->i64{var bytes:Bytes=Bytes.new();bytes.push(65).unwrap();let row=Row[origin static]{tag:bytes.view()};i64.from(row.tag.len())}",
            "B003",
        ),
        (
            "struct Row[origin a]{tag:ByteView[origin a]}\nfn f[origin a](tag:ByteView[origin a])->Row[origin a]{Row[origin static]{tag:b\"A\"}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "enum E[origin a]{Empty}\nfn f[origin a](e:E[origin a])->i64{match e{E[origin static].Empty=>{0}}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "enum E[origin a]{Full(ByteView[origin a]),Empty}\nfn main()->i64{var data:Bytes=Bytes.new();data.push(65).unwrap();let e=E[origin _].Full(data.view());match e{E[origin static].Full(v)=>{i64.from(v.len())},E[origin static].Empty=>{0}}}",
            "B003",
        ),
        (
            "struct Token[origin a]{}\nfn f[origin a](t:Token[origin a])->i64{let Token[origin static]{}=t;0}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "struct Token[origin a]{}\nfn main()->i64{let t=Token[origin _]{};0}",
            "T001",
        ),
        (
            "struct Token[origin a]{}\nfn main()->i64{let t=Token[origin static,origin static]{};0}",
            "T001",
        ),
        (
            "enum E[origin a]{Empty}\nfn main()->i64{let e=E.Empty[origin static]();0}",
            "T001",
        ),
        (
            "enum E[origin a]{Empty}\nfn main()->i64{let e=E[origin missing].Empty;0}",
            "N002",
        ),
        (
            "type Gate[origin a]=i64 where origin a:static\nfn f[origin a](p:ref[a] i64)->i64{Gate[origin a].from(1)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "struct Gate[origin a] where origin a:static{}\nfn f[origin a](p:ref[a] i64)->i64{let t=Gate[origin a]{};0}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "enum E[origin a]{Empty}\nfn main()->i64{let E=1;E[origin static].Empty()}",
            "T001",
        ),
        (
            "fn f[origin a]()->i64{0}\nfn main()->i64{f[origin static]}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn explicit_call_origins_preserve_declared_bounds_and_incoming_evidence() {
    for source in [
        "fn id[origin a](p:ref[a] i64)->ref[a] i64{p}\nfn f[origin a](p:ref[a] i64)->ref[a] i64{id[origin a](p)}\nfn main()->i64{let n=3;deref id[origin _](ref n)}",
        "fn keep[origin a](p:ref[a] i64,q:ref i64)->ref[a] i64{p}\nfn f[origin a](p:ref[a] i64)->ref[a] i64{let n=3;keep[origin a](p,ref n)}\nfn main()->i64{0}",
        "fn shorter[origin a,origin b](v:ByteView[origin a])->ByteView[origin b] where origin a:b{v}\nfn f[origin a,origin b](v:ByteView[origin a])->ByteView[origin b] where origin a:b{shorter[origin a,origin b](v)}\nfn main()->i64{i64.from(shorter[origin static,origin static](b\"A\").len())}",
        "struct Token[origin a]{}\nfn token[origin a]()->Token[origin a]{Token{}}\nfn main()->i64{let token=token[origin static]();0}",
        "fn gate[origin a](n:i64)->i64 where origin a:static{n}\nfn main()->i64{gate[origin _](1)}",
        "fn id[origin a](p:ref[a] i64)->ref[a] i64{p}\nfn stop()->never{loop{}}\nfn main()->i64{deref id[origin static](stop())}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}\n{source}", error.message));
    }
    for (source, code) in [
        (
            "fn id[origin a](p:ref[a] i64)->ref[a] i64{p}\nfn main()->i64{let n=3;deref id[origin static](ref n)}",
            "B003",
        ),
        (
            "fn id[origin a](p:ref[a] i64)->ref[a] i64{p}\nfn main()->i64{let n=3;deref id[origin static,origin static](ref n)}",
            "T001",
        ),
        (
            "fn keep[origin a](p:ref[a] i64,q:ref i64)->ref[a] i64{p}\nfn f[origin a](p:ref[a] i64)->ref[a] i64{let n=3;keep[origin a,origin _](p,ref n)}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn id[origin a](p:ref[a] i64)->ref[a] i64{p}\nfn stop()->never{loop{}}\nfn main()->i64{deref id[origin missing](stop())}",
            "N002",
        ),
        (
            "fn plain(n:i64)->i64{n}\nfn main()->i64{plain[origin static](1)}",
            "T001",
        ),
        (
            "fn gate[origin a]()->i64 where origin a:static{1}\nfn f[origin a](p:ref[a] i64)->i64{gate[origin a]()}\nfn main()->i64{0}",
            "B003",
        ),
        ("fn main()->i64{let f=1;f[origin static](1)}", "T001"),
        ("fn main()->i64{(1)[origin static](1)}", "T001"),
        (
            "struct Token[origin a]{}\nfn token[origin a]()->Token[origin a]{Token{}}\nfn main()->i64{let token=token[origin _]();0}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn explicit_integer_conversions_use_type_prefixes_and_normal_result_contracts() {
    for source in [
        "type Count=i64\nfn main()->i64{i64.from(1)+Count.wrapping_from(-1)+Count.saturating_from(2)}",
        "type Count=i64\nfn convert(n:i64)->Result[i64,NumericError]{Ok(Count.try_from(n)?)}\nfn main()->i64{match convert(1){Ok(n)=>{n},Err(e)=>{0}}}",
        "fn stop()->never{loop{}}\nfn main()->i64{i64.from(stop())}",
        "fn stop()->never{loop{}}\nfn f()->Result[i64,NumericError]{i64.try_from(stop())}\nfn main()->i64{0}",
        "enum Wrapper{from(i64)}\ntype Alias=Wrapper\nfn main()->i64{match Alias.from(7){Alias.from(n)=>{n}}}",
        "type Gate[origin a]=i64 where origin a:static\nfn main()->i64{Gate.from(1)}",
        "fn main()->i64{let i64=1;i64.wrapping_add(2)}",
        "fn main()->i64{let n=1;i64.from(deref (ref n))}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}\n{source}", error.message));
    }
    for (source, code) in [
        ("fn main()->i64{i64.from(true)}", "T001"),
        ("fn main()->i64{i64.from()}", "T001"),
        ("fn main()->i64{i64.wrapping_from(1,2)}", "T001"),
        ("fn main()->i64{i64.try_from(1)}", "T001"),
        ("fn main()->i64{i64.try_from(1);0}", "T003"),
        (
            "fn main()->Result[i64,IoError]{Ok(i64.try_from(1)?)}",
            "T001",
        ),
        (
            "fn main()->i64{var n=1;let p=mut n;let answer=i64.from(n);deref p=2;answer}",
            "B002",
        ),
        ("fn main()->i64{let i64=1;i64.from(2)}", "N002"),
        ("fn main()->i64{1.from(2)}", "N002"),
        ("fn main()->i64{bool.from(true)}", "N002"),
        (
            "type Unused[origin a]=i64\nfn main()->i64{Unused.from(1)}",
            "T001",
        ),
        ("fn main()->i64{i64.round_from(1)}", "T001"),
        ("fn main()->i64{i64.from(9223372036854775808)}", "T001"),
    ] {
        rejects(source, code);
    }
}

#[test]
fn alias_origin_parameters_preserve_bounds_and_expanded_input_elision() {
    for source in [
        "type Ref[origin a]=ref[a] i64\nfn forward[origin a](p:Ref[origin a])->Ref[origin a]{p}\nfn main()->i64{let n=7;let p:Ref[origin _]=ref n;deref forward(p)}",
        "type Ref[origin a]=ref[a] i64\nfn forward(p:Ref)->Ref{p}\nfn main()->i64{let n=7;deref forward(ref n)}",
        "type Unused[origin x]=i64\nfn choose[origin a,origin b](p:ref[a] i64,n:Unused[origin b])->ref i64{p}\nfn main()->i64{0}",
        "type Nested[origin a,origin b]=ref[a] ref[b] i64\nfn same[origin a,origin b](p:Nested[origin a,origin b])->Nested[origin a,origin b]{p}\nfn main()->i64{0}",
        "type Demand[origin a]=i64 where origin a:static\ntype Relay[origin b]=Demand[origin b]\nfn ok[origin a](p:ref[a] i64,n:Relay[origin a])->Relay[origin a]{n}\nfn pass(p:ref[static] i64)->i64{ok(p,3)}\nfn main()->i64{0}",
        "struct Row[origin a]{pub data:ByteView[origin a]}\ntype Family[origin a]=Row[origin a]\nfn main()->i64{let row:Family[origin static]=Family{data:b\"A\"};let Family{data}=row;i64.from(data.len())}",
        "enum Choice[origin a]{Some(ByteView[origin a]),None}\ntype Family[origin a]=Choice[origin a]\nfn main()->i64{let value:Family[origin static]=Family.Some(b\"A\");match value{Family.Some(data)=>{i64.from(data.len())},Family.None=>{0}}}",
        "type Demand[origin a]=i64 where origin a:static\nstruct Box[origin a]{n:Demand[origin a]}\nfn f[origin a](p:ref[a] i64,b:Box[origin a])->i64{b.n}\nfn pass(p:ref[static] i64)->i64{let b:Box[origin static]=Box{n:9};f(p,b)}\nfn main()->i64{0}",
    ] {
        check_source(source).unwrap();
    }
    for (source, code) in [
        (
            "type Ref[origin a]=ref[a] i64\nfn f(p:Ref[i64])->i64{0}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Ref[origin a,origin a]=ref[a] i64\nfn main()->i64{0}",
            "N001",
        ),
        ("type Ref[origin static]=i64\nfn main()->i64{0}", "N001"),
        (
            "type Bad[origin a]=i64 where origin a:missing\nfn main()->i64{0}",
            "N002",
        ),
        (
            "enum Choice[origin a]{Some(ByteView[origin a])}\ntype Fixed=Choice[origin static]\nfn bad[origin a](value:Choice[origin a])->i64{match value{Fixed.Some(piece)=>{i64.from(piece.len())}}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "type Ref[origin a]=ByteView[origin missing]\nfn main()->i64{0}",
            "N002",
        ),
        (
            "type A[origin a]=B[origin a]\ntype B[origin b]=A[origin b]\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Unused[origin x]=i64\nfn bad[origin a](n:Unused[origin a])->ref i64{ref 0}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "type Demand[origin a]=i64 where origin a:static\nfn bad[origin a](p:ref[a] i64)->Demand[origin a]{0}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "type Demand[origin a]=i64 where origin a:static\nfn bad[origin a](p:ref[a] i64)->i64{let n:Demand[origin a]=0;n}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "type Demand[origin a]=i64 where origin a:static\ntype Relay[origin b]=Demand[origin b]\nfn needs[origin a](p:ref[a] i64,n:Relay[origin a])->i64{n}\nfn main()->i64{let n=1;needs(ref n,3)}",
            "B003",
        ),
        (
            "type Demand[origin a]=i64 where origin a:static\nstruct Box[origin a]{n:Demand[origin a]}\nfn bad[origin a](p:ref[a] i64)->Box[origin a]{Box{n:0}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "type Unused[origin a]=i64\nfn main()->i64{let n:Unused[origin _]=0;n}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn transparent_aliases_preserve_identity_ownership_origins_and_inhabitation() {
    // Compact declarations must diagnose expansion growth before exhausting
    // compiler memory, including aliases unused by executable functions.
    let mut expansion = String::from("type A0=i64\n");
    for id in 1..=16 {
        expansion.push_str(&format!("type A{id}=Result[A{},A{}]\n", id - 1, id - 1));
    }
    expansion.push_str("fn main()->i64{0}");
    let Err(error) = check_source(&expansion) else {
        panic!("expansion growth was not diagnosed");
    };
    assert_eq!(error.code, "T010");
    assert_eq!(
        error.message,
        "type alias expansion exceeds the compiler type-size limit"
    );
    for source in [
        "type Count=i64\ntype Total=Count\nfn main()->Total{7}",
        "type Chunk=Bytes\nfn pass(b:Chunk)->Chunk{b}\nfn main()->i64{let b=pass(Bytes.new());i64.from(b.len())}",
        "type Packet=Record\nstruct Record{data:Bytes,n:i64}\nfn main()->i64{let Packet{n,data:_}=Packet{data:Bytes.new(),n:7};n}",
        "type Choice=Error\nenum Error{Data(i64),Empty}\nfn main()->i64{match Choice.Data(7){Choice.Data(n)=>{n},Choice.Empty=>{0}}}",
        "type Label=ByteView[origin static]\nfn prefix(v:Label)->ByteView{v}\nfn main()->i64{i64.from(prefix(b\"hi\").len())}",
        "type Failure=IoError\nfn fail()->Failure{Failure.Open}\nfn main()->i64{0}",
        "type Bottom=never\nfn stop()->Bottom{stop()}\nfn main()->i64{0}",
        "type Missing=Empty\nenum Empty{}\nfn f(x:Missing)->i64{match x{}}\nfn main()->i64{0}",
        "type Fixed=Row[origin static]\nstruct Row[origin a]{v:ByteView[origin a]}\nfn main()->i64{let Fixed{v}=Fixed{v:b\"hi\"};i64.from(v.len())}",
        "type Items=List[Bytes]\ntype Fallible=Result[Items,IoError]\nfn make()->Fallible{Ok(List[_].new())}\nfn main()->i64{match make(){Ok(items)=>{i64.from(items.len())},Err(e)=>{1}}}",
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for (source, code) in [
        ("type A=A\nfn main()->i64{0}", "T001"),
        (
            "type A=List[B]\ntype B=ref[static] A\nfn main()->i64{0}",
            "T001",
        ),
        ("type A=missing\nfn main()->i64{0}", "N002"),
        ("type i64=bool\nfn main()->i64{0}", "N001"),
        ("type A=i64\nstruct A{}\nfn main()->i64{0}", "N001"),
        ("type A=i64\nfn main()->A[i64]{0}", "T001"),
        ("type A=ByteView\nfn main()->i64{0}", "T001"),
        ("type A=ByteView[origin _]\nfn main()->i64{0}", "T001"),
        ("type A=ByteView[origin missing]\nfn main()->i64{0}", "N002"),
        (
            "type Chunk=Bytes\nfn take(b:Chunk)->i64{i64.from(b.len())}\nfn main()->i64{let b=Bytes.new();let n=take(b);n+i64.from(b.len())}",
            "B001",
        ),
        (
            "type Fallible=Result[void,IoError]\nfn fail()->Fallible{Ok(())}\nfn main()->i64{fail();0}",
            "T003",
        ),
        (
            "type Fixed=Row[origin static]\nstruct Row[origin a]{v:ByteView[origin a]}\nfn main()->i64{let b=Bytes.new();let Fixed{v}=Row{v:b.view()};i64.from(v.len())}",
            "B003",
        ),
        (
            "type Alias=A\nstruct A{n:i64}\nstruct B{n:i64}\nfn f(a:Alias)->B{a}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "struct Private{}\npub type Leaked=Private\nfn main()->i64{0}",
            "N003",
        ),
        (
            "struct Private{}\ntype Hidden=List[Private]\npub fn leak()->Hidden{List[_].new()}\nfn main()->i64{0}",
            "N003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn loop_targets_join_only_actual_exits_and_all_backedges() {
    let support = "fn stop()->never{stop()}\nfn target(a:i64,b:i64)->i64{a+b}\nenum Empty{}\n";
    for function in [
        "fn f()->i64{loop{break 7}}",
        "fn f()->never{loop{continue}}",
        "fn f()->never{loop{()}}",
        "fn f()->i64{loop{if false{break 7}}}",
        "fn f()->void{loop{break}}",
        "fn f()->never{loop{break stop()}}",
        "fn f()->Bytes{loop{let b=Bytes.new();break b}}",
        "fn f[origin a](p:mut[a] i64)->mut[a] i64{loop{break p}}",
        "fn f()->i64{while {break}{};0}",
        "fn f()->never{while {continue}{}}",
        "fn f()->i64{'outer:loop{loop{break 'outer 7}}}",
        "fn f(flag:bool,var b:Bytes)->i64{loop{if flag{let _=move b;b=Bytes.new();continue};break i64.from(b.len())}}",
        "fn f()->i64{loop{if stop(){break true}else{break ()}}}",
        "fn f()->i64{loop{target(stop(),{break true})}}",
        "fn f(e:Empty)->i64{loop{match e {} }}",
        "fn f(e:Result[Empty,i64])->i64{loop{match e {Ok(x)=>{break true},Err(n)=>{break n}}}}",
        "fn f()->i64{var x=1;var y=2;var p=mut x;let old=loop{let saved=move p;p=mut y;break saved};deref old=7;deref p=8;x+y}",
        "fn f()->i64{var n=0;'scan:while {n=n+1;if n<3{continue 'scan};if n==5{break 'scan};true}{n=n+1};n}",
    ] {
        let source = format!("{support}{function}\nfn main()->i64{{0}}");
        check_source(&source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for (function, code) in [
        ("fn f()->i64{loop{1}}", "T001"),
        ("fn f()->void{while true{break ()}}", "T001"),
        (
            "fn f(flag:bool)->i64{loop{if flag{break true}else{break 1}}}",
            "T001",
        ),
        ("fn f()->i64{break 1}", "T005"),
        ("fn f()->i64{loop{continue 'missing}}", "N002"),
        ("fn f()->i64{loop{break absent}}", "N002"),
        ("fn f()->i64{while {continue}{};0}", "T002"),
        (
            "fn f(flag:bool,b:Bytes)->i64{loop{if flag{let _=move b;continue};break i64.from(b.len())}}",
            "B001",
        ),
        (
            "fn f(flag:bool,b:Bytes)->i64{'outer:loop{loop{let _=move b;continue 'outer}}}",
            "B001",
        ),
        ("fn f()->ref[static] i64{loop{let x=1;break ref x}}", "B003"),
        (
            "fn f()->i64{loop{if stop(){break absent}else{break ()}}}",
            "N002",
        ),
    ] {
        rejects(&format!("{support}{function}\nfn main()->i64{{0}}"), code);
    }
}

#[test]
fn resolved_types_calls_and_exhaustive_patterns() {
    let valid = "enum Error { Bad(i64), Empty }\nfn parse(x: i64) -> Result[i64, Error] { if x < 0 { return Err(Error.Bad(x)) }\nOk(x) }\nfn main() -> i64 { match parse(3) { Ok(x) => { x }, Err(e) => { match e { Error.Bad(n) => { n }, Error.Empty => { 0 } } } } }";
    check_source(valid).unwrap_or_else(|error| panic!("{}", error.message));
    for (source, code) in [
        ("fn main() -> i64 { missing() }", "N002"),
        ("fn main() -> i64 { let x: Unknown = 1\n0 }", "N002"),
        ("fn main() -> i64 { let x: i64 = IoError.Open\n0 }", "T001"),
        ("fn main() -> i64 { true }", "T001"),
        (
            "struct Entry[origin a,origin a] {}\nfn main()->i64{0}",
            "N001",
        ),
        (
            "struct Entry[origin a] { piece:ByteView[origin b] }\nfn main()->i64{0}",
            "N002",
        ),
        (
            "enum Choice[origin a] { Piece(ByteView), Empty }\nfn main()->i64{0}",
            "T001",
        ),
        (
            "struct Entry[origin a] { piece:ByteView[origin _] }\nfn main()->i64{0}",
            "T001",
        ),
        (
            "struct Entry[origin a] { nested:Token[origin a,origin static] }\nstruct Token[origin a] {}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "struct Entry[origin a] { nested:Token[i64] }\nstruct Token[origin a] {}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "fn f() -> never { return 0 }\nfn main() -> i64 { 0 }",
            "T001",
        ),
        (
            "enum Error { Bad, Empty }\nfn main() -> i64 { match Error.Bad { Error.Bad => { 0 } } }",
            "T004",
        ),
        ("fn main() -> i64 { print_i64(1)?\n0 }", "T001"),
        ("fn main() -> i64 { print_i64(1)\n0 }", "T003"),
    ] {
        rejects(source, code);
    }
}

#[test]
fn affine_transfer_and_exclusive_access() {
    check_source("struct Packet { data: Bytes }\nfn steal() -> Bytes { Packet { data: Bytes.new() }.data }\nfn main() -> i64 { 0 }").unwrap();
    for source in [
        "fn use(x: Bytes) -> i64 { i64.from(x.len()) }\nfn main() -> i64 { let x = Bytes.new()\nlet n=use(x)\nn+i64.from(x.len()) }",
        "fn use(x: Bytes) -> i64 { i64.from(x.len()) }\nfn main() -> i64 { let x = Bytes.new()\nlet n = use(move x)\ni64.from(x.len()) }",
        "fn steal(x: ref Bytes) -> Bytes { move deref x }\nfn main() -> i64 { 0 }",
        "fn main() -> i64 { var xs: List[Bytes] = List[_].new()\nxs.try_push(Bytes.new()).unwrap()\nlet stolen = xs[0]\ni64.from(stolen.len()) }",
        "fn main() -> i64 { var xs: List[Bytes] = List[_].new()\nxs.try_push(Bytes.new()).unwrap()\nlet stolen = move xs[0]\ni64.from(stolen.len()) }",
        "fn use(x: Bytes) -> bool { true }\nfn main() -> i64 { let x = Bytes.new()\nwhile use(move x) {}\n0 }",
    ] {
        rejects(source, "B001");
    }
    rejects(
        "fn main() -> i64 { let x = Bytes.new()\nx.push(1).unwrap()\n0 }",
        "B004",
    );
    rejects(
        "fn use(x: mut Bytes) -> i64 { i64.from(x.len()) }\nfn main() -> i64 { var xs: List[Bytes] = List[_].new()\nxs.try_push(Bytes.new()).unwrap()\nlet shared=ref xs;use(mut shared[0]) }",
        "B004",
    );
    rejects(
        "fn size(input: ref Bytes, later: i64) -> i64 { i64.from(input.len()) + later }\nfn main() -> i64 { var input = Bytes.new()\nsize(ref input, { input.push(1).unwrap()\n0 }) }",
        "B002",
    );
    rejects(
        "fn use(x: mut Bytes, y: ByteView) -> i64 { i64.from(y.len()) }\nfn main() -> i64 { var x = Bytes.new()\nuse(mut x, x.view()) }",
        "B002",
    );
    rejects(
        "fn main() -> Result[i64, IoError] { var x = Bytes.new()\nlet v = x.view()\nx.push(1).unwrap()\nprint_view(v)?\nOk(0) }",
        "B002",
    );
}

#[test]
fn taking_writable_storage_preserves_ownership_and_view_rules() {
    check_source(
        "fn rewrite(var input: ByteView) -> i64 { let prior = input\nvar owner = Bytes.new()\nowner.push(65).unwrap()\ninput = owner.view()\ni64.from(prior.len()) + i64.from(input.at(0)) }\nfn normalize(var input: Bytes) -> Bytes { input.push(65).unwrap()\nlet n = i64.from(input.len())\nlet old = move input\ninput = Bytes.new()\ninput.push(u8.from(n)).unwrap()\ninput }\nfn main() -> i64 { let input = normalize(Bytes.new())\nrewrite(input.view()) }",
    )
    .unwrap_or_else(|error| panic!("{}", error.message));
    for (source, code) in [
        (
            "fn edit(input: Bytes) -> void { input.push(65).unwrap() }\nfn main() -> i64 { 0 }",
            "B004",
        ),
        (
            "fn edit(var input: Bytes) -> Bytes { input }\nfn forward(input:ref Bytes)->Bytes{edit(deref input)}\nfn main()->i64{0}",
            "B001",
        ),
        (
            "fn edit(var input: Bytes) -> Bytes { input }\nfn main() -> i64 { let input = Bytes.new()\nlet output = edit(move input)\ni64.from(input.len()) }",
            "B001",
        ),
        (
            "fn edit(var input: Bytes) -> i64 { let view = input.view()\ninput.push(65).unwrap()\ni64.from(view.len()) }\nfn main() -> i64 { 0 }",
            "B002",
        ),
        (
            "fn edit(var input: Bytes) -> Bytes { let prior = move input\ninput.push(65).unwrap()\ninput }\nfn main() -> i64 { 0 }",
            "B001",
        ),
        (
            "fn edit(var input: ByteView) -> i64 { { let owner = Bytes.new()\ninput = owner.view() }\ni64.from(input.len()) }\nfn main() -> i64 { 0 }",
            "B003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn retired_parameter_modes_reject_at_the_header() {
    for mode in ["move", "move mut", "mut move", "var mut", "var ref"] {
        rejects(
            &format!("fn edit({mode} input: Bytes) -> void {{}}\nfn main() -> i64 {{ 0 }}"),
            "parse",
        );
    }
}

#[test]
fn view_provenance_survives_control_flow() {
    rejects(
        "fn main() -> Result[i64, IoError] { var x = Bytes.new()\nlet v = if true { x.view() } else { x.view() }\nx.push(1).unwrap()\nprint_view(v)?\nOk(0) }",
        "B002",
    );
    rejects(
        "fn main() -> Result[i64, IoError] { var x = Bytes.new()\nvar y = Bytes.new()\nvar v = x.view()\nwhile false { v = y.view() }\ny.push(1).unwrap()\nprint_view(v)?\nOk(0) }",
        "B002",
    );
    rejects(
        "fn main() -> i64 { let v = Bytes.new().view()\ni64.from(v.len()) }",
        "B003",
    );
    rejects(
        "enum Choice { Owned(Bytes), Empty }\nfn main() -> i64 { let v = match Choice.Owned(Bytes.new()) { Choice.Owned(owner) => { owner.view() }, Choice.Empty => { b\"\" } }\ni64.from(v.len()) }",
        "B003",
    );
    rejects(
        "fn main() -> i64 { let v = { let x = Bytes.new()\nx.view() }\ni64.from(v.len()) }",
        "B003",
    );
    rejects(
        "fn view(x: Bytes) -> ByteView { x.view() }\nfn main() -> i64 { 0 }",
        "B003",
    );
    rejects(
        "fn main() -> i64 { var owner = Bytes.new()\nlet parent = owner.view()\nvar child = parent.slice(0, 0)\nlet kept = child.slice(0, 0)\nchild = b\"\"\nowner.push(1).unwrap()\ni64.from(kept.len()) }",
        "B002",
    );
    rejects(
        "fn main() -> i64 { let kept = Bytes.new().view().slice(0, 0)\ni64.from(kept.len()) }",
        "B003",
    );
}

#[test]
fn loop_backedges_and_condition_exits_preserve_view_origins() {
    for source in [
        "fn main() -> i64 { let x = Bytes.new()\nvar y = Bytes.new()\nvar v = x.view()\nvar i = 0\nwhile i < 2 { y.push(1).unwrap()\nlet n = v.len()\nv = y.view()\ni = i + 1 }\n0 }",
        "fn main() -> i64 { let x = Bytes.new()\nlet y = Bytes.new()\nvar z = Bytes.new()\nvar v = x.view()\nvar w = y.view()\nvar i = 0\nwhile i < 3 { z.push(1).unwrap()\nlet n = v.len()\nv = w\nw = z.view()\ni = i + 1 }\n0 }",
        "fn main() -> i64 { let x = Bytes.new()\nvar y = Bytes.new()\nvar v = x.view()\nwhile { v = y.view()\nfalse } { return 0 }\ny.push(1).unwrap()\ni64.from(v.len()) }",
    ] {
        rejects(source, "B002");
    }
}

#[test]
fn taking_a_view_still_borrows_its_storage_during_the_call() {
    rejects(
        "fn use(piece: ByteView, later: i64) -> i64 { i64.from(piece.len()) + later }\nfn main() -> i64 { var owner = Bytes.new()\nuse(owner.view().slice(0, 0), { owner.push(1).unwrap()\n0 }) }",
        "B002",
    );
    rejects(
        "fn use(v: ByteView, owner: mut Bytes) -> i64 { owner.push(1).unwrap()\ni64.from(v.len()) }\nfn main() -> i64 { var owner = Bytes.new()\nuse(owner.view(), mut owner) }",
        "B002",
    );
}

#[test]
fn resolved_liveness_and_reinitialization_preserve_invalid_programs() {
    // Scalar reads can end the view before exclusive activation.
    check_source("fn f(n: i64, b: mut Bytes, later: i64) -> i64 { n + later }\nfn main() -> i64 { var b = Bytes.new()\nlet v = b.view()\nf(i64.from(v.len()), mut b, i64.from(v.len())) }").unwrap();
    for source in [
        "fn f(n: i64, b: mut Bytes, later: i64) -> i64 { n + later }\nfn main() -> i64 { var b = Bytes.new()\nlet v = b.view()\nlet result=f(i64.from(v.len()), mut b, i64.from(v.len()));result+i64.from(v.len()) }",
        "fn f(v: ByteView, b: mut Bytes) -> i64 { i64.from(v.len()) }\nfn main() -> i64 { var b = Bytes.new()\nlet v = b.view()\nf(v, mut b) }",
        "fn main() -> i64 { var b = Bytes.new()\nlet v = b.view()\n{ let v = b\"\"\nb.push(1).unwrap()\nlet _ = v.len() }\ni64.from(v.len()) }",
        "fn main() -> i64 { var a = Bytes.new()\nlet b = Bytes.new()\nvar v = a.view()\nif true { v = b.view() }\na.push(1).unwrap()\ni64.from(v.len()) }",
        "fn main() -> i64 { var a = Bytes.new()\nlet b = Bytes.new()\nvar v = a.view()\nwhile false { v = b.view() }\na.push(1).unwrap()\ni64.from(v.len()) }",
    ] {
        rejects(source, "B002");
    }
    for source in [
        "fn main() -> i64 { var b = Bytes.new()\nlet old = move b\nif true { b = Bytes.new() }\ni64.from(b.len()) }",
        "struct R { data: Bytes }\nfn main() -> i64 { var r = R { data: Bytes.new() }\nlet old = move r\nr.data = Bytes.new()\n0 }",
        "struct R { data: Bytes, n: i64 }\nfn consume(r: R) -> i64 { r.n }\nfn main() -> i64 { var r = R { data: Bytes.new(), n: 1 }\nr.n = consume(move r)\n0 }",
        "fn consume(b: Bytes) -> bool { b.len() > 0 }\nfn main() -> i64 { var b = Bytes.new()\nwhile consume(move b) { b = Bytes.new() }\ni64.from(b.len()) }",
    ] {
        rejects(source, "B001");
    }
    rejects(
        "fn main() -> i64 { let b = Bytes.new()\nlet old = move b\nb = Bytes.new()\n0 }",
        "B004",
    );
}

#[test]
fn references_preserve_authority_origins_and_retained_candidates() {
    for source in [
        "fn identity(value: ref i64) -> ref i64 { value }\nfn main() -> i64 { let x = 3\nderef identity(ref x) }",
        "fn rebind[origin a](target: mut mut[a] i64, source: mut[a] i64) -> void { deref target = move source }\nfn main() -> i64 { 0 }",
        "fn edit(value: mut i64) -> void { deref value = 4 }\nfn main() -> i64 { var x = 0\nedit(mut x)\nx }",
        "fn main() -> i64 { var x = 0\nlet parent = mut x\nlet child = ref deref parent\nlet n = deref child\nlet relocated = move parent\nderef relocated = 4\nn }",
        "struct Pair { left: i64, right: i64 }\nfn main() -> i64 { var pair = Pair { left: 1, right: 2 }\nlet p = mut pair\nlet a = mut p.left\nlet b = mut p.right\nderef a = deref b\nderef a + deref b }",
        "fn main() -> i64 { var value = 0\nvar parent = mut value\nvar i = 0\nwhile i < 2 { parent = mut deref parent\ni = i + 1 }\nderef parent = 3\nvalue }",
        "fn main() -> i64 { var view = b\"\"\n{ let owner = Bytes.new()\nview = owner.view()\nlet n = view.len() }\nview = b\"new\"\ni64.from(view.len()) }",
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for (source, code) in [
        (
            "fn force[origin a](value: ByteView[origin a]) -> ByteView[origin static] where origin a: static { value }\nfn bad(value: Bytes) -> ByteView[origin static] { force(value.view()) }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        (
            "fn save[origin a](target: mut ByteView[origin a], source: ByteView[origin a]) -> void { deref target = source }\nfn bad(target: mut ByteView[origin static], input: ref Bytes) -> ByteView[origin static] { save(target, input.view())\nderef target }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        (
            "fn bad(value: Bytes, witness: ref i64) -> ref Bytes { ref value }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        (
            "fn main() -> i64 { var saved = b\"\"\nvar i = 0\nwhile i < 2 { let owner = Bytes.new()\nlet n = saved.len()\nsaved = owner.view()\ni = i + 1 }\n0 }",
            "B003",
        ),
        (
            "fn main() -> i64 { var saved = b\"\"\n{ let owner = Bytes.new()\nsaved = owner.view() }\n{ i64.from(saved.len()) } }",
            "B003",
        ),
        (
            "fn main() -> i64 { let x = 0\nlet p = mut x\nderef p }",
            "B004",
        ),
        (
            "fn main() -> i64 { var x = 0\nvar p = ref x\nderef p = 2\nx }",
            "B004",
        ),
        (
            "fn edit(p: ref mut i64) -> void { deref deref p = 2 }\nfn main() -> i64 { 0 }",
            "B004",
        ),
        (
            "fn main() -> i64 { var x = 0\nlet p = mut x\nlet relocated = p\nderef relocated + deref p }",
            "B001",
        ),
        (
            "fn main() -> i64 { var x = 0\nlet p = mut x\nlet child = ref deref p\nderef p = 2\nderef child }",
            "B002",
        ),
        (
            "fn main() -> i64 { var x = 0\nlet p = mut x\nlet child = mut deref p\nlet n = deref p\nderef child + n }",
            "B002",
        ),
        (
            "fn edit(p: mut i64) -> void { deref p = 2 }\nfn main() -> i64 { var x = 0\nlet p = mut x\nlet child = ref deref p\nedit(move p)\nderef child }",
            "B002",
        ),
        (
            "fn main() -> i64 { var x = 0\nlet p = mut x\nlet n = x\nderef p + n }",
            "B002",
        ),
        (
            "fn bad[origin a](value: i64) -> ref[a] i64 { ref value }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        (
            "fn choose(a: ref i64, b: ref i64) -> ref i64 { a }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        (
            "fn bad[origin a, origin b](a: ref[a] i64) -> ref[b] i64 { a }\nfn main() -> i64 { 0 }",
            "B003",
        ),
        ("fn main() -> i64 { let p = ref 1\nderef p }", "B003"),
        (
            "fn main() -> i64 { let initial = 0\nvar p = ref initial\n{ let x = 2\np = ref x }\nderef p }",
            "B003",
        ),
        (
            "fn choose[origin a](a: ref[a] i64, b: ref[a] i64) -> ref[a] i64 { a }\nfn main() -> i64 { var a = 1\nvar b = 2\nlet result = choose(ref a, ref b)\nb = 3\nderef result }",
            "B002",
        ),
        (
            "fn save[origin a](target: mut ByteView[origin a], source: ByteView[origin a]) -> void { deref target = source }\nfn main() -> i64 { var saved = b\"\"\n{ let owner = Bytes.new()\nsave(mut saved, owner.view()) }\ni64.from(saved.len()) }",
            "B003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn exclusive_control_flow_preserves_correlated_capabilities() {
    let prefix =
        "fn probe(first:bool)->i64 {var a=1\nvar b=2\nvar parent=mut a\nlet replacement=mut b\n";
    let suffix = "\nderef parent=10\nderef child=20\nderef parent}\nfn main()->i64{probe(true)+probe(false)}";
    for selection in [
        "let child=if first {let old=mut deref parent\nparent=move replacement\nmove old}else{mut deref replacement}",
        "let child=if first {if first {let old=mut deref parent\nparent=move replacement\nmove old}else{mut deref replacement}}else{mut deref replacement}",
    ] {
        let source = format!("{prefix}{selection}{suffix}");
        check_source(&source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    let reborrow = format!(
        "{prefix}let child=if first{{let old=mut deref parent\nparent=move replacement\nmove old}}else{{mut deref replacement}}\nlet descendant=mut deref child\nderef parent=10\nderef descendant=20\nderef parent}}\nfn main()->i64{{probe(true)+probe(false)}}"
    );
    check_source(&reborrow).unwrap();
    let relayed = format!(
        "fn relay(value:mut i64)->mut i64{{move value}}\n{prefix}let selected=if first{{let old=mut deref parent\nparent=move replacement\nmove old}}else{{mut deref replacement}}\nlet child=relay(move selected){suffix}"
    );
    check_source(&relayed).unwrap();
    check_source(
        r#"enum Side{Left,Right}
fn probe(side:Side)->i64{
var a=1
var b=2
var parent=mut a
let replacement=mut b
let child=match side{
Side.Left=>{let old=mut deref parent
parent=move replacement
move old},
Side.Right=>{mut deref replacement}}
deref parent=10
deref child=20
deref parent}
fn main()->i64{probe(Side.Left)+probe(Side.Right)}"#,
    )
    .unwrap();
    rejects(
        &format!(
            "{prefix}let child=if first{{mut deref parent}}else{{mut deref replacement}}{suffix}"
        ),
        "B002",
    );
    // Entry/backedge value relationships preserve this peer proof on both
    // paths. Reused issuance IDs alone did not establish the permission.
    check_source(
        r#"fn repeated(first:bool)->i64{
var a=1
var b=2
var parent=mut a
var replacement=mut b
var i=0
while i<2 {
let child=if first {swap(mut parent,mut replacement)
mut deref replacement}else{mut deref replacement}
deref parent=10
deref child=20
i=i+1}
deref parent}
fn main()->i64{0}"#,
    )
    .unwrap();
    // Exporting grounded input transport remains usable across invocations;
    // each call must acquire complete unsuspended incoming authority anew.
    check_source(
        r#"fn choose[origin a](a:mut[a] i64,b:mut[a] i64,first:bool)->mut[a] i64{
if first{move a}else{move b}}
fn main()->i64{
var a=1
var b=2
let parent_a=mut a
let parent_b=mut b
var i=0
while i<2{
let selected=choose(mut deref parent_a,mut deref parent_b,i==0)
deref selected=10
i=i+1}
deref parent_a+deref parent_b}"#,
    )
    .unwrap();
}

#[test]
fn matching_reads_takes_or_borrows_payloads_without_erasing_owners() {
    let declarations = r#"enum Packet { Data(Bytes) }
fn read(packet:ref Packet)->ref Bytes{match packet{Packet.Data(data)=>{data}}}
fn edit(packet:mut Packet)->mut Bytes{match mut deref packet{Packet.Data(data)=>{data}}}
fn consume(data:Bytes)->i64{i64.from(data.len())}
fn inspect(data:ref Bytes)->i64{i64.from(data.len())}
fn factory()->Packet{Packet.Data(Bytes.new())}
enum Number{Value(i64)}
fn copied(view:ByteView)->Result[ByteView,void]{Ok(view)}
fn read_view(view:ByteView)->i64{i64.from(view.len())}
enum Choice[origin a]{Left(ByteView[origin a]),Right(ByteView[origin a])}
fn reset[origin a](slot:mut Choice[origin a])->ByteView[origin static]{match mut deref slot{Choice.Left(value)=>{deref value=b"fixed";deref value},Choice.Right(value)=>{deref value=b"fixed";deref value}}}"#;
    for body in [
        "let packet=factory();let first=match ref packet{Packet.Data(data)=>{i64.from(data.len())}};first+match ref packet{Packet.Data(data)=>{i64.from(data.len())}}",
        "var packet=factory();let data=edit(mut packet);data.push(65).unwrap();i64.from(read(ref packet).len())",
        "let packet=factory();match packet{Packet.Data(data)=>{consume(move data)}}",
        "match factory(){Packet.Data(data)=>{consume(move data)}}",
        "let packet=factory();inspect(match ref packet{Packet.Data(data)=>{data}})",
        "let packet=factory();read_view(match ref packet{Packet.Data(data)=>{data.view()}})",
        "inspect(match ref factory(){Packet.Data(data)=>data})",
        "read_view(match ref factory(){Packet.Data(data)=>data.view()})",
        "var n:Result[i64,void]=Ok(7);match mut n{Ok(value)=>{deref value=9},Err(unit)=>{()}};match n{Ok(value)=>{value},Err(unit)=>{0}}",
        "let a=Bytes.new();let view=match copied(a.view()){Ok(view)=>{view},Err(unit)=>{b\"\"}};i64.from(view.len())",
        "var a=Bytes.new();var value=Choice.Left(a.view());match mut value{Choice.Left(view)=>{deref view=b\"fixed\"},Choice.Right(view)=>{deref view=b\"fixed\"}};a.push(65).unwrap();match value{Choice.Left(view)=>{i64.from(view.len())},Choice.Right(view)=>{i64.from(view.len())}}",
        "var a=Bytes.new();var b=Bytes.new();let value=if true{Choice.Left(a.view())}else{Choice.Right(b.view())};match value{Choice.Left(view)=>{b.push(65).unwrap();i64.from(view.len())},Choice.Right(view)=>{a.push(65).unwrap();i64.from(view.len())}}",
        "var a=Bytes.new();var value=Choice.Left(a.view());let fixed=reset(mut value);i64.from(fixed.len())",
        "let value:Choice[origin static]=Choice.Left(b\"left\");match value{Choice.Left(view)=>{read_view(view)},Choice.Right(view)=>{read_view(view)}}",
        "let escaped=match factory(){Packet.Data(data)=>{data}};i64.from(escaped.len())",
    ] {
        let source = format!("{declarations}\nfn main()->i64{{{body}}}");
        check_source(&source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for (body, code) in [
        (
            "let escaped=match ref factory(){Packet.Data(data)=>data};inspect(escaped)",
            "B003",
        ),
        (
            "let escaped=match ref factory(){Packet.Data(data)=>data.view()};read_view(escaped)",
            "B003",
        ),
        (
            "let packet=factory();match ref packet{Packet.Data(data)=>{consume(move deref data)}}",
            "B001",
        ),
        (
            "let packet=factory();match packet{Packet.Data(data)=>{data.len()}};i64.from(read(ref packet).len())",
            "B001",
        ),
        (
            "let packet=factory();match deref (ref packet){Packet.Data(data)=>{i64.from(data.len())}}",
            "B001",
        ),
        (
            "match mut factory(){Packet.Data(data)=>{i64.from(data.len())}}",
            "B004",
        ),
        (
            "let packet=factory();match mut packet{Packet.Data(data)=>{i64.from(data.len())}}",
            "B004",
        ),
        (
            "var packet=factory();let data=edit(mut packet);packet=factory();i64.from(data.len())",
            "B002",
        ),
        (
            "read_view(match factory(){Packet.Data(data)=>{if true{data.view()}else{Bytes.new().view()}}})",
            "B003",
        ),
        (
            "let escaped=match Number.Value(7){Number.Value(value)=>{ref value}};deref escaped",
            "B003",
        ),
        (
            "let escaped=match factory(){Packet.Data(data)=>{ref data}};i64.from(escaped.len())",
            "B003",
        ),
    ] {
        rejects(&format!("{declarations}\nfn main()->i64{{{body}}}"), code);
    }
    rejects(
        "enum E[origin a]{Left(ByteView[origin a]),Right(ByteView[origin a])}\nfn bad[origin a](input:ByteView[origin a])->ByteView[origin static]{let value:E[origin a]=E.Left(input);match value{E.Left(view)=>{b\"\"},E.Right(view)=>{view}}}\nfn main()->i64{0}",
        "B003",
    );
    rejects(
        "enum Packet { Data(Bytes) }\nfn bad(packet:ref mut Packet)->void{match mut deref deref packet{Packet.Data(data)=>{data.push(65).unwrap()}}}\nfn main()->i64{0}",
        "B004",
    );
}

#[test]
fn inactive_borrowed_payloads_keep_declared_lifetimes_without_data_supply() {
    for source in [
        "enum E[origin a]{Empty,Ref(ref[a] i64)}\nfn main()->i64{let e:E[origin static]=E.Empty;match e{E.Empty=>{0},E.Ref(value)=>{deref value}}}",
        "enum E[origin a]{Empty,Ref(ref[a] i64)}\nfn main()->i64{var e:E[origin static]=E.Empty;match mut e{E.Empty=>{0},E.Ref(value)=>{deref deref value}}}",
        "struct P[origin a]{owner:Bytes,r:ref[a] i64}\nenum E[origin a]{Empty,Data(P[origin a])}\nfn main()->i64{let e:E[origin static]=E.Empty;match e{E.Empty=>{0},E.Data(value)=>{deref value.r}}}",
        "enum E[origin a,origin b] where origin b:a{Empty,Ref(ref[a] ref[b] i64)}\nfn main()->i64{let e:E[origin static,origin static]=E.Empty;match e{E.Empty=>{0},E.Ref(value)=>{deref deref value}}}",
        "enum E[origin a,origin b] where origin b:a{Empty,Ref(ref[a] ref[b] i64)}\nfn inner[origin a,origin b](r:ref[a] ref[b] i64)->ref[b] i64{deref r}\nfn good[origin a,origin b](x:ref[a] ref[b] i64)->i64{let e:E[origin a,origin b]=E.Empty;match e{E.Empty=>{0},E.Ref(value)=>{deref inner(value)}}}\nfn main()->i64{0}",
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    let declarations = "enum E[origin a]{Empty,Ref(ref[a] i64)}\nfn identity[origin a](value:ref[a] i64)->ref[a] i64{value}\nfn empty[origin a]()->E[origin a]{E.Empty}";
    for body in [
        "let e:E[origin a]=E.Empty;match e{E.Empty=>{input},E.Ref(value)=>{let copy=value;let widened:ref[static] i64=copy;widened}}",
        "let e:E[origin a]=E.Empty;match e{E.Empty=>{input},E.Ref(value)=>{let copy=identity(value);let widened:ref[static] i64=copy;widened}}",
        "let e:E[origin a]=empty();match e{E.Empty=>{input},E.Ref(value)=>{let widened:ref[static] i64=value;widened}}",
    ] {
        rejects(
            &format!(
                "{declarations}\nfn bad[origin a](input:ref[a] i64)->ref[a] i64{{{body}}}\nfn main()->i64{{0}}"
            ),
            "B003",
        );
    }
    for (selected, arm) in [
        ("if flag{ref left}else{ref right}", "{deref value}"),
        ("if flag{left}else{right}", "{value}"),
    ] {
        // Only the live alternative supplies a pointer. A real nonstatic
        // pointer or a private producer's unknown payload still competes with it.
        for right in ["E.Empty", "E.Data(input)", "empty()"] {
            let source = format!(
                "enum E[origin a]{{Empty,Data(ByteView[origin a])}}\nfn empty[origin a]()->E[origin a]{{E.Empty}}\nfn select[origin a](input:ByteView[origin a],flag:bool)->ByteView[origin static]{{let left:E[origin a]=E.Data(b\"known\");let right:E[origin a]={right};let selected={selected};match selected{{E.Empty=>{{b\"\"}},E.Data(value)=>{arm}}}}}\nfn main()->i64{{0}}"
            );
            if right == "E.Empty" {
                check_source(&source).unwrap();
            } else {
                rejects(&source, "B003");
            }
        }
    }
    check_source(
        "enum E[origin a]{Empty,Data(ByteView[origin a])}\nfn select[origin a](input:E[origin a],flag:bool)->ByteView[origin static]{match ref input{E.Empty=>{let selected=if flag{E[origin a].Data(b\"known\")}else{input};match selected{E.Empty=>{b\"\"},E.Data(value)=>{value}}},E.Data(_)=>{b\"\"}}}\nfn main()->i64{0}",
    ).unwrap();
    rejects(
        "enum E[origin a]{Empty,Ref(ref[a] i64)}\nfn main()->i64{let e=E.Empty;match e{E.Empty=>{0},E.Ref(value)=>{deref value}}}",
        "T001",
    );
}

#[test]
fn exclusive_slot_replacement_preserves_shared_referent_contents() {
    let declarations = r#"struct Row[origin data]{piece:ByteView[origin data],payload:Bytes}
struct Rows[origin slot,origin data]{parent:mut[slot] Row[origin data],previous:ref[slot] ByteView[origin data]}
fn old[origin slot,origin data](var parent:mut[slot] Row[origin data],next:mut[slot] Row[origin data])->Rows[origin slot,origin data]{
let previous=replace(mut parent,move next)
Rows{parent:parent,previous:ref previous.piece}
}
fn new[origin outer,origin slot,origin data](parent:mut[outer] mut[slot] Row[origin data],next:mut[slot] Row[origin data])->mut[outer] Row[origin data]{
deref parent=move next
mut deref deref parent
}"#;
    // The displaced descriptor is owned; only `new` lends through a continuing slot.
    check_source(&format!("{declarations}\nfn main()->i64{{0}}")).unwrap();
    let owners = "var a=Bytes.new();var b=Bytes.new();var left=Row{piece:a.view(),payload:Bytes.new()};var right=Row{piece:b.view(),payload:Bytes.new()};var parent=mut left;";
    for body in [
        "let Rows{parent:parent,previous:previous}=old(parent,mut right);deref parent=Row{piece:b.view(),payload:Bytes.new()};i64.from((deref previous).len())",
        "let child=new(mut parent,mut right);let before=i64.from(child.piece.len());deref parent=Row{piece:b.view(),payload:Bytes.new()};before",
    ] {
        check_source(&format!("{declarations}\nfn main()->i64{{{owners}{body}}}")).unwrap();
    }
    for body in [
        "let child=new(mut parent,mut right);deref parent=Row{piece:b.view(),payload:Bytes.new()};i64.from(child.piece.len())",
        "let Rows{parent:parent,previous:previous}=old(parent,mut right);a.push(65).unwrap();i64.from((deref previous).len())",
    ] {
        rejects(
            &format!("{declarations}\nfn main()->i64{{{owners}{body}}}"),
            "B002",
        );
    }
    check_source(&format!(r#"{declarations}
fn main()->i64{{let a=Bytes.new();let b=Bytes.new()
let escaped={{var left=Row{{piece:a.view(),payload:Bytes.new()}};var right=Row{{piece:b.view(),payload:Bytes.new()}};var parent=mut left;let Rows{{parent:parent,previous:previous}}=old(parent,mut right);deref previous}}
i64.from(escaped.len())}}"#)).unwrap();
    rejects(
        &format!(
            r#"{declarations}
fn main()->i64{{let a=Bytes.new();let b=Bytes.new()
let escaped={{var left=Row{{piece:a.view(),payload:Bytes.new()}};var right=Row{{piece:b.view(),payload:Bytes.new()}};var parent=mut left;let Rows{{parent:parent,previous:previous}}=old(parent,mut right);previous}}
i64.from((deref escaped).len())}}"#
        ),
        "B003",
    );
}

#[test]
fn loop_convergence_includes_current_capability_footprints() {
    rejects(
        r#"fn probe(count:i64)->i64 {
    var a=10
    var b=20
    var c=30
    var d=40
    var p=mut a
    var q=mut b
    var r=mut c
    var s=mut d
    var i=0
    while i<count {
        p=mut deref q
        q=mut deref r
        r=mut deref s
        s=mut deref p
        i=i+1
    }
    d=99
    deref p
}
fn main()->i64 { probe(3) }
"#,
        "B002",
    );
}

#[test]
fn exclusive_slot_replacement_preserves_outgoing_lineage() {
    let replace = "fn rebind[origin slot,origin a](parent:mut[slot] mut[a] i64,replacement:mut[a] i64)->mut[slot] i64{deref parent=move replacement;mut deref deref parent}\n";
    check_source(&format!("{replace}fn main()->i64{{var a=1;var b=2;var parent=mut a;let child=rebind(mut parent,mut b);deref child=3;deref parent=4;deref parent}}")).unwrap();
    check_source(&format!("{replace}fn main()->i64{{0}}")).unwrap();
    for (access, place) in [
        ("deref parent=4;deref child", "deref parent"),
        ("parent=mut c;deref child", "parent"),
    ] {
        let source = format!(
            "{replace}fn main()->i64{{var a=1;var b=2;var c=3;var parent=mut a;let child=rebind(mut parent,mut b);{access}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("live slot child must conflict");
        assert_eq!(error.code, "B002", "{}\n{source}", error.message);
        assert_eq!(&source[error.span.start..error.span.end], place);
        assert!(error.span.start >= source.find("fn main").unwrap());
    }
    // Embedded validity alone cannot export a child of continuing descriptor storage.
    let source = "fn bad[origin a](parent:mut mut[a] i64,replacement:mut[a] i64)->mut[a] i64{deref parent=move replacement;mut deref deref parent}\nfn main()->i64{0}";
    let error = check_source(source)
        .err()
        .expect("inner-origin child must not escape");
    assert_eq!(error.code, "B003", "{}", error.message);
    assert_eq!(
        &source[error.span.start..error.span.end],
        "mut deref deref parent"
    );
    let old = "struct Peers[origin a]{parent:mut[a] i64,previous:mut[a] i64}\nfn old[origin a](var parent:mut[a] i64,replacement:mut[a] i64)->Peers[origin a]{let previous=replace(mut parent,move replacement);Peers{parent:parent,previous:mut deref previous}}\n";
    check_source(&format!("{old}fn main()->i64{{var a=1;var b=2;var parent=mut a;let Peers{{parent:parent,previous:child}}=old(parent,mut b);deref parent=10;deref child=20;deref parent+deref child}}")).unwrap();
    check_source(&format!("{old}fn write_pair(left:mut i64,right:mut i64)->void{{deref left=31;deref right=32}}\nfn main()->i64{{var a=1;var b=2;var parent=mut a;let Peers{{parent:parent,previous:child}}=old(parent,mut b);write_pair(mut deref parent,mut deref child);deref parent+deref child}}")).unwrap();
    let ancestor = "fn ancestor[origin a](slot:mut mut[a] i64,parent:mut[a] i64)->mut[a] i64{deref slot=mut deref parent;move parent}\n";
    // An ordinary result must be ready even when the function has saved a child
    // in caller storage. This is a definition obligation, not a caller privilege.
    rejects(&format!("{ancestor}fn main()->i64{{0}}"), "B002");
    let varying = "fn varying[origin a](slot:mut mut[a] i64,parent:mut[a] i64,first:bool)->mut[a] i64{if first{deref slot=mut deref parent;move parent}else{let child=mut deref parent;deref slot=move parent;move child}}\n";
    // One valid lending branch cannot discharge the suspended-parent exit.
    rejects(&format!("{varying}fn main()->i64{{0}}"), "B002");
    rejects(
        "fn bad[origin a](slot:mut mut[a] i64)->void{var local=1;deref slot=mut local}\nfn main()->i64{0}",
        "B003",
    );
    rejects(
        "fn readonly[origin a](source:ref mut[a] i64,slot:mut mut[a] i64)->void{deref slot=mut deref deref source}\nfn main()->i64{0}",
        "B004",
    );
}

#[test]
fn exclusive_output_transport_requires_grounded_all_path_authority() {
    let declarations = [
        r#"fn relay(value:mut i64)->mut i64{move value}"#,
        r#"fn forward(value:mut i64)->mut i64{relay(move value)}"#,
        r#"fn choose[origin a](a:mut[a] i64,b:mut[a] i64,first:bool)->mut[a] i64{
if first {return forward(move a)}
move b}"#,
        r#"fn roundtrip(var value:mut i64)->mut i64{
var i=0
while i<2 {value=relay(move value);i=i+1}
move value}"#,
    ];
    let main = r#"fn main()->i64{
var first=1
var second=2
let parent_a=mut first
let parent_b=mut second
let a=mut deref parent_a
let b=mut deref parent_b
let selected=choose(move a,move b,true)
deref selected=5
let next=roundtrip(mut deref parent_b)
deref next=7
deref parent_a+deref parent_b}"#;
    for declarations in [
        declarations.join("\n"),
        declarations
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n"),
    ] {
        let source = format!("{declarations}\n{main}");
        check_source(&source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    // Checked interface minima preserve the ready incoming source across
    // recursive edges; these nonreturning cases are checked, not executed.
    for declarations in [
        "fn circular(value:mut i64)->mut i64{circular(move value)}",
        // Every returning edge is rooted in the supplied value.
        "fn circular(value:mut i64)->mut i64{if true{return move value}\ncircular(move value)}",
        "fn circular(value:mut i64)->mut i64{other(move value)}\nfn other(value:mut i64)->mut i64{circular(move value)}",
    ] {
        check_source(&format!(
            r#"{declarations}
fn main()->i64{{var value=1
let parent=mut value
let child=mut deref parent
let result=circular(move child)
deref result=7
deref parent}}"#
        ))
        .unwrap();
    }
    // Ordinary scalar recursion shares the same checked-program route.
    check_source("fn count(n:i64)->i64{if n==0{0}else{count(n-1)}}\nfn main()->i64{count(3)}")
        .unwrap();
}

#[test]
fn shared_nominal_graphs_are_classified_once_without_hiding_cycles() {
    let mut source = String::from("struct T0 { value: i64 }\n");
    for level in 1..=24 {
        let child = level - 1;
        source.push_str(&format!(
            "struct T{level} {{ left: T{child}, right: T{child} }}\n"
        ));
    }
    source.push_str("fn first(value:ref T24)->ref i64{ref value");
    for _ in 0..24 {
        source.push_str(".left");
    }
    source.push_str(".value}\nfn forward(value:ref T24)->ref i64{first(value)}\nfn main()->i64{0}");
    check_source(&source).unwrap_or_else(|error| panic!("{}", error.message));
    for source in [
        "struct R { data: Bytes, cycle: List[R] }\nfn main() -> i64 { 0 }",
        "enum E { Data(Bytes), Cycle(List[E]) }\nfn main() -> i64 { 0 }",
    ] {
        check_source(source).unwrap();
    }
    rejects(
        "struct R { next: Result[Bytes, R] }\nfn main() -> i64 { 0 }",
        "T001",
    );
    rejects(
        "struct Leaf { data: Bytes }\nstruct Pair { left: Leaf, right: Leaf }\nfn consume(p: Pair) -> i64 { 0 }\nfn main() -> i64 { let p = Pair { left: Leaf { data: Bytes.new() }, right: Leaf { data: Bytes.new() } }\nlet n=consume(p)\nn+i64.from(p.left.data.len()) }",
        "B001",
    );
}

#[test]
fn last_use_and_disjoint_record_fields_are_useful() {
    for source in [
        "fn main() -> i64 { var x = Bytes.new()\nlet v = x.view()\nlet n = i64.from(v.len())\nx.push(1).unwrap()\nn }",
        "struct Pair { left: Bytes, right: Bytes }\nfn main() -> i64 { var pair = Pair { left: Bytes.new(), right: Bytes.new() }\nlet view = pair.left.view()\npair.right.push(1).unwrap()\ni64.from(view.len()) }",
        "fn size(input: ByteView) -> i64 { i64.from(input.len()) }\nfn main() -> i64 { size(Bytes.new().view()) }",
        "struct Pair { left: i64, right: i64 }\nfn bump(a: mut i64, b: mut i64) -> i64 { deref a = deref a + 1\nderef b = deref b + 1\nderef a + deref b }\nfn main() -> i64 { var pair = Pair { left: 1, right: 2 }\nbump(mut pair.left, mut pair.right) }",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}", error.message));
    }
}

#[test]
fn shared_result_components_preserve_origins_holders_and_preparations() {
    for (source, code) in [
        (
            "fn same[origin a](r:Result[ByteView[origin a],ByteView[origin a]])->void{()}\nfn bad[origin a,origin b](r:Result[ByteView[origin a],ByteView[origin b]])->void{same(move r)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn f[origin a,origin b](r:Result[Result[ByteView[origin a],void],void])->Result[Result[ByteView[origin b],void],void] where origin a:b {Ok(r?)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn f[origin a,origin b](r:Result[i64,Result[ByteView[origin a],void]])->Result[i64,Result[ByteView[origin b],void]] where origin a:b {let n:i64=r?\nOk(n)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn same[origin a](r:Result[ByteView[origin a],ByteView[origin a]])->void{()}\nfn bad[origin a,origin b](r:Result[ByteView[origin a],ByteView[origin b]])->void{same({let copy=r\ncopy})}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn same[origin a](r:Result[ByteView[origin a],ByteView[origin a]])->void{()}\nfn bad[origin a,origin b](r:Result[ByteView[origin a],ByteView[origin b]])->void{same(if true {r}else{r})}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn select[origin a,origin b,origin o](a:ByteView[origin a], b:ByteView[origin b])->Result[ByteView[origin o],void] where origin a:o,origin b:o { Ok(a) }\nfn main()->i64{var a=Bytes.new()\nvar b=Bytes.new()\nlet r=select(a.view(),b.view())\nb.push(65).unwrap()\nmatch r{Ok(v)=>{i64.from(v.len())},Err(e)=>{0}}}",
            "B002",
        ),
        (
            "fn take(r:Result[ByteView,Bytes], n:i64)->i64{n}\nfn main()->i64{var data=Bytes.new()\nlet r:Result[ByteView,Bytes]=Ok(data.view())\ntake(move r,{data.push(65).unwrap()\n0})}",
            "B002",
        ),
        (
            "fn main()->i64{var r:Result[ByteView,void]=Err(())\n{let data=Bytes.new()\nr=Ok(data.view())}\nmatch r{Ok(v)=>{i64.from(v.len())},Err(e)=>{0}}}",
            "B003",
        ),
        (
            "fn save[origin a](r:mut Result[ByteView[origin a],void], v:ByteView[origin a])->void{deref r=Ok(v)}\nfn main()->i64{var r:Result[ByteView,void]=Err(())\n{let data=Bytes.new()\nsave(mut r,data.view())}\nmatch r{Ok(v)=>{i64.from(v.len())},Err(e)=>{0}}}",
            "B003",
        ),
        (
            "fn f[origin a,origin b](r:Result[ByteView[origin a],ByteView[origin b]])->ByteView[origin a]{match r{Ok(v)=>{v},Err(v)=>{v}}}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn same[origin a](r:Result[ByteView[origin a],ByteView[origin a]])->void{()}\nfn bad[origin a,origin b](r:Result[ByteView[origin a],ByteView[origin b]])->void{same(r)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn force[origin a](r:Result[ByteView[origin a],void])->Result[ByteView[origin a],void] where origin a:static { r }\nfn f(data:Bytes)->i64{let r:Result[ByteView,void]=Ok(data.view())\nlet x=force(r)\n0}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn bad[origin a]()->Result[i64,ByteView[origin a]]{let data=Bytes.new()\nlet r:Result[i64,ByteView]=Err(data.view())\nlet n:i64=r?\nOk(n)}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn main()->i64{let r:Result[ByteView,void]=Ok(Bytes.new().view())\n0}",
            "B003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn loop_stable_outputs_and_stores_retain_newly_present_result_components() {
    for call in ["result=identity(saved)", "save(mut result,saved)"] {
        let declarations = "fn identity(r:Result[ByteView,void])->Result[ByteView,void]{r}\nfn save[origin a](target:mut Result[ByteView[origin a],void], r:Result[ByteView[origin a],void])->void{deref target=r}\n";
        let loop_body = format!(
            "var saved:Result[ByteView,void]=Err(())\nvar i=0\nwhile i<2 {{{call}\nsaved=Ok(data.view())\ni=i+1}}"
        );
        let read = "match result {Ok(v)=>{i64.from(v.at(0))},Err(e)=>{0}}";
        rejects(
            &format!(
                "{declarations}fn main()->i64{{var result:Result[ByteView,void]=Err(())\n{{var data=Bytes.new()\ndata.push(65).unwrap()\n{loop_body}}}\n{read}}}"
            ),
            "B003",
        );
        rejects(
            &format!(
                "{declarations}fn main()->i64{{var result:Result[ByteView,void]=Err(())\nvar data=Bytes.new()\ndata.push(65).unwrap()\n{{{loop_body}}}\ndata.push(66).unwrap()\n{read}}}"
            ),
            "B002",
        );
    }
}

#[test]
fn shared_list_components_check_storage_and_invariant_applications() {
    for (source, code) in [
        (
            "fn main()->i64{var saved:List[ByteView]=List[_].new()\n{let data=Bytes.new()\nsaved.try_push(data.view()).unwrap()}\ni64.from(saved[0].len())}",
            "B003",
        ),
        (
            "fn append[origin a](saved:mut List[ByteView[origin a]],v:ByteView[origin a])->void{saved.try_push(v).unwrap()}\nfn main()->i64{var saved:List[ByteView]=List[_].new()\n{let data=Bytes.new()\nappend(mut saved,data.view())}\ni64.from(saved[0].len())}",
            "B003",
        ),
        (
            "fn main()->i64{var saved:List[ByteView]=List[_].new()\nsaved.try_push(Bytes.new().view()).unwrap()\ni64.from(saved[0].len())}",
            "B003",
        ),
        (
            "fn append[origin a](saved:mut List[ByteView[origin a]],v:ByteView[origin a])->void{saved.try_push(v).unwrap()}\nfn main()->i64{var saved:List[ByteView]=List[_].new()\nappend(mut saved,Bytes.new().view())\ni64.from(saved[0].len())}",
            "B003",
        ),
        (
            "fn save[origin a](target:mut ByteView[origin a],v:ByteView[origin a])->void{deref target=v}\nfn fresh()->Bytes{var data=Bytes.new()\ndata.push(65).unwrap()\nmove data}\nfn main()->i64{var target=b\"\"\nsave(mut target,fresh().view())\ni64.from(target.at(0))}",
            "B003",
        ),
        (
            "fn take(saved:List[ByteView],n:i64)->i64{n}\nfn main()->i64{var data=Bytes.new()\nvar saved:List[ByteView]=List[_].new()\nsaved.try_push(data.view()).unwrap()\ntake(move saved,{data.push(65).unwrap()\n0})}",
            "B002",
        ),
        (
            "fn main()->i64{var owners:List[Bytes]=List[_].new()\nowners.try_push(Bytes.new()).unwrap()\nlet view=owners[0].view()\nowners.try_push(Bytes.new()).unwrap()\ni64.from(view.len())}",
            "B002",
        ),
        (
            "fn same[origin a](saved:List[Result[ByteView[origin a],ByteView[origin a]]])->void{()}\nfn bad[origin a,origin b](saved:List[Result[ByteView[origin a],ByteView[origin b]]])->void{same({let relocated=move saved\nmove relocated})}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "fn main()->i64{var saved:List[ByteView[origin static]]=List[_].new()\nlet data=Bytes.new()\nsaved.try_push(data.view()).unwrap()\n0}",
            "B003",
        ),
    ] {
        rejects(source, code);
    }
    check_source("fn save[origin a](target:mut ByteView[origin a],v:ByteView[origin a],n:i64)->void{deref target=v}\nfn main()->i64{var target=b\"\"\nsave(mut target,Bytes.new().view(),{return 0})}").unwrap();
}

#[test]
fn inferred_application_equalities_recheck_all_suppliers() {
    for source in [
        r#"fn same[origin a](x: Result[ByteView[origin a], i64], y: Result[ByteView[origin a], i64]) -> void {}
fn anchor[origin a](x: Result[ByteView[origin a], i64], witness: Result[ByteView[origin a], i64]) -> void {}
fn probe[origin a, origin b](left: ByteView[origin a], right: ByteView[origin b], witness: Result[ByteView[origin a], i64]) -> void {
    let x: Result[ByteView[origin _], i64] = Ok(left)
    let y: Result[ByteView[origin _], i64] = Ok(right)
    same(x, y)
    anchor(x, witness)
}
fn main() -> i64 { 0 }"#,
        r#"fn same[origin a](x:ref List[ByteView[origin a]],y:ref List[ByteView[origin a]])->void{}
fn anchor[origin a](x:ref List[ByteView[origin a]],witness:ref List[ByteView[origin a]])->void{}
fn probe[origin a,origin b](left:ByteView[origin a],right:ByteView[origin b],witness:ref List[ByteView[origin a]])->void{
var x:List[ByteView]=List[_].new()
var y:List[ByteView]=List[_].new()
x.try_push(left).unwrap()
y.try_push(right).unwrap()
same(ref x,ref y)
anchor(ref x,witness)
}
fn main()->i64{0}"#,
        r#"fn anchor[origin a](x:ref List[ByteView[origin a]],witness:ref List[ByteView[origin a]])->void{}
fn probe[origin a](left:ByteView[origin a],witness:ref List[ByteView[origin a]])->void{
var x:List[ByteView]=List[_].new()
x.try_push(left).unwrap()
anchor(ref x,witness)
let short=Bytes.new()
x.try_push(short.view()).unwrap()
}
fn main()->i64{0}"#,
    ] {
        rejects(source, "B003");
    }
    // Inferred applications can share a shorter valid region. The one-way
    // bound supplies validity, not equality of the two rigid input origins.
    check_source(
        r#"fn same[origin a](x:Result[ByteView[origin a],i64],y:Result[ByteView[origin a],i64])->void{}
fn anchor[origin a](x:Result[ByteView[origin a],i64],witness:Result[ByteView[origin a],i64])->void{}
fn probe[origin a,origin b](left:ByteView[origin a],right:ByteView[origin b],witness:Result[ByteView[origin b],i64])->void where origin a:b{
let x:Result[ByteView,i64]=Ok(left)
let y:Result[ByteView,i64]=Ok(right)
same(x,y)
anchor(x,witness)
}
fn main()->i64{0}"#,
    )
    .unwrap();
    // Extraction and escaping error are separate coercion boundaries, even
    // when their enclosing Result repeats the same destination origin.
    for input in [
        "Result[ByteView[origin a],ByteView[origin b]]",
        "Result[ByteView[origin b],ByteView[origin a]]",
    ] {
        check_source(&format!("fn f[origin a,origin b](r:{input})->Result[ByteView[origin b],ByteView[origin b]] where origin a:b{{Ok(r?)}}\nfn main()->i64{{0}}")).unwrap();
    }
}

#[test]
fn loop_stable_list_outputs_and_stores_retain_appended_components() {
    for call in [
        "result=identity(move saved)\nsaved=List[_].new()",
        "save(mut result,ref saved)",
    ] {
        let source = format!(
            "fn identity[origin a](saved:List[ByteView[origin a]])->List[ByteView[origin a]]{{move saved}}\nfn save[origin a](target:mut List[ByteView[origin a]],source:ref List[ByteView[origin a]])->void{{if source.len()>0 {{target.try_push(source[0]).unwrap()}}}}\nfn main()->i64{{var result:List[ByteView]=List[_].new()\n{{var data=Bytes.new()\ndata.push(65).unwrap()\nvar saved:List[ByteView]=List[_].new()\nvar i=0\nwhile i<2 {{{call}\nsaved.try_push(data.view()).unwrap()\ni=i+1}}}}\ni64.from(result[0].len())}}"
        );
        rejects(&source, "B003");
    }
}

#[test]
fn deferred_outlives_constraints_recheck_later_rigid_destinations() {
    let invalid = r#"fn requires[origin a,origin b](x:Result[ByteView[origin a],i64],y:Result[ByteView[origin b],i64])->void where origin a:b {}
fn anchor[origin b](y:Result[ByteView[origin b],i64],witness:Result[ByteView[origin b],i64])->void {}
fn probe[origin b](long:ByteView[origin b],witness:Result[ByteView[origin b],i64])->void {
    let short=Bytes.new()
    let x:Result[ByteView,i64]=Ok(short.view())
    let y:Result[ByteView,i64]=Ok(long)
    requires(x,y)
    anchor(y,witness)
}
fn main()->i64{0}
"#;
    rejects(invalid, "B003");
    let transitive = invalid.replace(
        "requires(x,y)",
        "let middle:Result[ByteView,i64]=Ok(long)\n    requires(x,middle)\n    requires(middle,y)",
    );
    rejects(&transitive, "B003");
    let valid = invalid.replace("Ok(short.view())", "Ok(long)");
    check_source(&valid).unwrap();
}

#[test]
fn referenced_shared_contents_preserve_origins_aliases_and_storage_effects() {
    for source in [
        r#"struct Row[origin a]{piece:ByteView[origin a],payload:Bytes}
fn save[origin a](row:mut[a] Row[origin a],piece:ByteView[origin a])->void{row.piece=piece}
fn main()->Result[i64,IoError]{var row=Row{piece:b"A",payload:Bytes.new()};save(mut row,b"B");print_view(row.piece)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn copy[origin rho,origin a](row:ref[rho] Row[origin a])->ByteView[origin a]{row.piece}
fn main()->Result[i64,IoError]{var data=Bytes.new(); data.push(65).unwrap(); let row=Row{piece:data.view()}; let result=copy(ref row); print_view(result)?; Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn slot[origin rho,origin a](row:ref[rho] Row[origin a])->ref[rho] ByteView[origin a]{ref row.piece}
fn main()->Result[i64,IoError]{let row:Row[origin static]=Row{piece:b"A"}; let result=slot(ref row); print_view(deref result)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a],other:ByteView[origin a]}
fn main()->Result[i64,IoError]{var first=Bytes.new();first.push(65).unwrap();var second=Bytes.new();second.push(66).unwrap();var row=Row{piece:first.view(),other:second.view()};let alias=mut row;alias.piece=b"C";first.push(68).unwrap();print_view(alias.piece)?;print_view(alias.other)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn save[origin rho,origin a](target:mut[rho] Row[origin a], value:ByteView[origin a])->void{target.piece=value}
fn main()->Result[i64,IoError]{var row:Row[origin static]=Row{piece:b"A"};save(mut row,b"B"); print_view(row.piece)?;Ok(0)}
"#,
        r#"fn add[origin rho,origin a](values:mut[rho] List[ByteView[origin a]],value:ByteView[origin a])->void{values.try_push(value).unwrap()}
fn main()->Result[i64,IoError]{var values:List[ByteView[origin static]]=List[_].new();add(mut values,b"A");print_view(values[0])?;Ok(0)}
"#,
        r#"fn copy[origin rho,origin a](value:ref[rho] ByteView[origin a])->ByteView[origin a]{deref value}
fn main()->Result[i64,IoError]{let value=b"A";let slot=ref value;let outer=ref slot;print_view(copy(deref outer))?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn main()->Result[i64,IoError]{let result=(ref Row{piece:b"A"}).piece;print_view(result)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
struct Outer[origin a]{row:Row[origin a],count:i64}
fn get[origin rho,origin a](outer:ref[rho] Outer[origin a])->ref[rho] Row[origin a]{ref outer.row}
fn main()->Result[i64,IoError]{var data=Bytes.new();data.push(65).unwrap();var outer=Outer{row:Row{piece:data.view()},count:0};let row=get(ref outer);outer.count=9;print_view(row.piece)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn copy[origin rho,origin a](row:ref[rho] Row[origin a])->ByteView[origin a]{row.piece}
fn forward[origin a](input:ByteView[origin a])->ByteView[origin a]{let row=Row{piece:input};copy(ref row)}
fn main()->i64{0}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn copy[origin r,origin s,origin a](row:ref[r] ref[s] Row[origin a])->ByteView[origin a]{row.piece}
fn main()->Result[i64,IoError]{let row=Row{piece:b"A"};let slot=ref row;print_view(copy(ref slot))?;Ok(0)}
"#,
        r#"struct Row[origin a]{payload:Bytes,piece:ByteView[origin a]}
fn owned[origin rho,origin a](row:ref[rho] Row[origin a])->ByteView[origin rho]{row.payload.view()}
fn main()->Result[i64,IoError]{var data=Bytes.new();data.push(65).unwrap();let row=Row{payload:move data,piece:b"B"};let result=owned(ref row);print_view(result)?;Ok(0)}
"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn main()->Result[i64,IoError]{
var first=Row{piece:b"A"}
var second=Row{piece:b"B"}
var parent=mut first
let child=ref deref parent
parent=mut second
print_view(child.piece)?
parent.piece=b"C"
print_view(parent.piece)?
Ok(0)
}"#,
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    }
    for (source, code) in [
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn slot[origin rho,origin a](row:ref[rho] Row[origin a])->ref[a] ByteView[origin a]{ref row.piece}
fn main()->i64{0}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn slot[origin rho,origin a](row:ref[rho] Row[origin a])->ref[rho] ByteView[origin a]{ref row.piece}
fn bad[origin a](input:ByteView[origin a])->ref[a] ByteView[origin a]{let row=Row{piece:input};slot(ref row)}
fn main()->i64{0}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn main()->Result[i64,IoError]{var data=Bytes.new();data.push(65).unwrap();var left=Row{piece:data.view()};var right=Row{piece:b"B"};let chosen=if true{mut left}else{mut right};chosen.piece=b"C";data.push(66).unwrap();print_view(left.piece)?;print_view(right.piece)?;Ok(0)}
"#,
            "B002",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn save[origin rho,origin a](target:mut[rho] Row[origin a],value:ByteView[origin a])->void{target.piece=value}
fn main()->Result[i64,IoError]{var data=Bytes.new();data.push(65).unwrap();var row=Row{piece:b""};save(mut row,data.view());data.push(66).unwrap();print_view(row.piece)?;Ok(0)}
"#,
            "B002",
        ),
        (
            r#"struct Row[origin a]{payload:Bytes,piece:ByteView[origin a]}
fn self_store[origin a](row:mut[a] Row[origin a])->void{row.piece=row.payload.view()}
fn main()->i64{0}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn main()->Result[i64,IoError]{var row=Row{piece:b""};let alias=mut row;{var data=Bytes.new();data.push(65).unwrap();alias.piece=data.view();}; print_view(alias.piece)?;Ok(0)}
"#,
            "B003",
        ),
        (
            r#"fn main()->Result[i64,IoError]{
var data=Bytes.new()
data.push(65).unwrap()
var saved:List[ByteView]=List[_].new()
let alias=mut saved
var done=false
while not done {alias.try_push(data.view()).unwrap();done=true}
data.push(66).unwrap()
print_view(alias[0])?
Ok(0)
}"#,
            "B002",
        ),
        (
            "enum Chain[origin a]{Empty, Next(ref[a] Chain[origin a])}\nfn main()->i64{0}",
            "T010",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a],payload:Bytes}
fn save[origin a](piece:mut ByteView[origin a],payload:ref[a] Bytes)->void{deref piece=payload.view()}
fn main()->Result[i64,IoError]{
var data=Bytes.new()
data.push(65).unwrap()
var row=Row{piece:b"old",payload:move data}
save(mut row.piece,ref row.payload)
row.payload=Bytes.new()
print_view(row.piece)?
Ok(0)
}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{pointer:ref[a] i64,data:i64}
fn save[origin a](pointer:mut ref[a] i64,value:ref[a] i64)->void{deref pointer=value}
fn main()->Result[i64,IoError]{
let external=0
var row=Row{pointer:ref external,data:65}
save(mut row.pointer,ref row.data)
row.data=66
print_i64(deref row.pointer)?
Ok(0)
}
"#,
            "B003",
        ),
        (
            r#"struct Token[origin a] {}
fn get[origin r,origin a,origin b](value:ref[r] Token[origin a])->ref[r] Token[origin b] where origin a:b,origin b:a {value}
fn bad()->ref[static] Token[origin static]{let token:Token[origin static]=Token{};get(ref token)}
fn main()->i64{0}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a]}
fn get[origin r,origin a,origin b](value:ref[r] Row[origin a])->ref[r] Row[origin b] where origin a:b,origin b:a {value}
fn bad()->ref[static] Row[origin static]{let row:Row[origin static]=Row{piece:b"A"};get(ref row)}
fn main()->i64{0}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a]{piece:ByteView[origin a],data:Bytes}
fn f(row:ref Row[origin static])->void{let owned=move deref row}
fn main()->i64{0}
"#,
            "B001",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn outgoing_storage_keeps_borrows_live_after_the_callees_last_pointer_use() {
    for source in [
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn bad[origin a](target:mut Row[origin a],data:mut[a] Bytes)->void{
target.piece=data.view()
data.set(0,66)}
fn main()->i64{0}"#,
        r#"fn bad[origin a](target:mut ByteView[origin a],data:mut[a] Bytes)->void{
deref target=data.view()
data.set(0,66)}
fn main()->i64{0}"#,
        // The original pointer is moved and the projected pointer is dead.
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn slot[origin r,origin a](row:mut[r] Row[origin a])->mut[r] ByteView[origin a]{mut row.piece}
fn bad[origin a](target:mut Row[origin a],data:mut[a] Bytes)->void{
let projected=slot(move target)
deref projected=data.view()
data.set(0,66)}
fn main()->i64{0}"#,
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn bad[origin a](target:mut Row[origin a],data:mut[a] Bytes,save:bool)->void{
if save {target.piece=data.view()}
data.set(0,66)}
fn main()->i64{0}"#,
        // Later replacement cannot discharge an earlier deferred conflict.
        r#"fn identity(value:mut Bytes)->mut Bytes{move value}
fn bad[origin a](target:mut ByteView[origin a],var data:mut[a] Bytes)->void{
data=identity(move data)
deref target=data.view()
data.set(0,66)
deref target=b"fixed"}
fn main()->i64{0}"#,
    ] {
        rejects(source, "B002");
    }
    for source in [
        // Precise replacement releases the outgoing borrow before mutation.
        r#"struct Row[origin a]{piece:ByteView[origin a]}
fn release[origin a](target:mut Row[origin a],data:mut[a] Bytes)->void{
target.piece=data.view()
target.piece=b"fixed"
data.set(0,66)}
fn main()->i64{0}"#,
        r#"fn release[origin a](target:mut ByteView[origin a],data:mut[a] Bytes)->void{
deref target=data.view()
deref target=b"fixed"
data.set(0,66)}
fn main()->i64{0}"#,
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
}

#[test]
fn exact_incoming_replacement_releases_only_overwritten_contents() {
    for source in [
        r#"fn reset[origin a](slot:mut ByteView[origin a])->ByteView[origin static]{deref slot=b"fixed";deref slot}
fn main()->i64{0}"#,
        r#"struct Row[origin a]{piece:ByteView[origin a],other:ByteView[origin a]}
fn reset[origin a](row:mut Row[origin a])->ByteView[origin static]{row.piece=b"fixed";row.piece}
fn main()->i64{0}"#,
        r#"fn reset[origin a](slot:mut ByteView[origin a],first:bool)->ByteView[origin static]{
if first {deref slot=b"left"}else{deref slot=b"right"}
deref slot}
fn main()->i64{0}"#,
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for source in [
        // The untouched sibling still carries its incoming origin.
        r#"struct Row[origin a]{piece:ByteView[origin a],other:ByteView[origin a]}
fn bad[origin a](row:mut Row[origin a])->ByteView[origin static]{row.piece=b"fixed";row.other}
fn main()->i64{0}"#,
        // A write on only one continuing path does not replace every value.
        r#"fn bad[origin a](slot:mut ByteView[origin a],first:bool)->ByteView[origin static]{
if first {deref slot=b"fixed"}
deref slot}
fn main()->i64{0}"#,
        // The loop can run zero times.
        r#"fn bad[origin a](slot:mut ByteView[origin a],again:bool)->ByteView[origin static]{
while again {deref slot=b"fixed"}
deref slot}
fn main()->i64{0}"#,
        // Caller retention follows the signature, not the callee's write.
        r#"fn reset[origin a](slot:mut ByteView[origin a])->void{deref slot=b"fixed"}
fn bad[origin a](slot:mut ByteView[origin a])->ByteView[origin static]{reset(mut deref slot);deref slot}
fn main()->i64{0}"#,
    ] {
        rejects(source, "B003");
    }
}

#[test]
fn nominal_applications_check_requirements_inference_and_component_retention() {
    for source in [
        r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn get[origin a,origin b](value:Link[origin a,origin b])->ByteView[origin b]{value.first}
fn main()->i64{0}"#,
        r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn f[origin b](long:ByteView[origin b])->ByteView[origin b]{let short=Bytes.new()
let link:Link=Link{first:short.view(),second:long}
link.second}
fn main()->i64{0}"#,
        r#"struct Token[origin a,origin b] where origin a:b {}
fn proof[origin a,origin b](token:Token[origin a,origin b])->Token[origin a,origin b]{Token{}}
fn main()->i64{let token:Token[origin static,origin static]=Token{}
0}"#,
        r#"enum Item[origin a] {Empty
Value(ByteView[origin a])}
fn get[origin a](item:Item[origin a])->ByteView[origin a]{match item{Item.Empty=>{b""}, Item.Value(value)=>{value}}}
fn main()->i64{let item=Item.Value(b"A")
i64.from(get(item).at(0))}"#,
        r#"enum Choice[origin a] where origin a:static {Piece(ByteView[origin a]),Empty}
fn main()->i64{let choice:Choice[origin static]=Choice.Empty
0}"#,
    ] {
        check_source(source)
            .unwrap_or_else(|error| panic!("{}: {}\n{source}", error.code, error.message));
    }
    for (source, code) in [
        (
            r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn f[origin b](long:ByteView[origin b])->void{let short=Bytes.new()
let link:Link[origin _,origin b]=Link{first:short.view(),second:long}}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn get[origin a,origin b](value:Link[origin a,origin b])->ByteView[origin b]{value.second}
fn f[origin b](long:ByteView[origin b])->ByteView[origin b]{let short=Bytes.new()
let link:Link=Link{first:short.view(),second:long}
get(link)}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn f[origin b](long:ByteView[origin b])->void{var link:Link[origin _,origin b]=Link{first:long,second:long}
let short=Bytes.new()
link.first=short.view()}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Token[origin a,origin b] where origin a:b {}
fn main()->i64{let token=Token{}
0}"#,
            "T001",
        ),
        (
            r#"struct Bundle[origin a] {piece:ByteView[origin a]
count:i64}
fn main()->i64{var data=Bytes.new()
let bundle=Bundle{piece:data.view(),count:{data.push(1).unwrap()
0}}
0}"#,
            "B002",
        ),
        (
            r#"struct Link[origin a,origin b] where origin a:b {first:ByteView[origin a]
second:ByteView[origin b]}
fn same[origin x](value:Link[origin x,origin x])->void{}
fn bad[origin a,origin b](value:Link[origin a,origin b])->void{same(value)}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Token[origin a,origin b] where origin a:b {}
fn make[origin a,origin b]()->Token[origin a,origin b]{Token{}}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Token[origin a,origin b] where origin a:b {}
enum Gate[origin a,origin b]{Empty
Payload(Token[origin a,origin b])}
fn make[origin a,origin b]()->Gate[origin a,origin b]{Gate.Empty}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Holder[origin a]{owner:Bytes
piece:ByteView[origin a]}
fn main()->i64{let owner=Bytes.new()
let holder=Holder{piece:owner.view(),owner:move owner}
0}"#,
            "B002",
        ),
        (
            r#"struct Holder[origin a]{owner:Bytes
piece:ByteView[origin a]}
fn main()->i64{let owner=Bytes.new()
let holder=Holder{owner:move owner,piece:owner.view()}
0}"#,
            "B001",
        ),
        (
            r#"struct Holder[origin a]{piece:ByteView[origin a]}
fn main()->i64{let holder=Holder{piece:Bytes.new().view()}
0}"#,
            "B003",
        ),
        (
            r#"struct Holder[origin a]{piece:ByteView[origin a]}
fn read[origin a](holder:Holder[origin a],later:i64)->i64{i64.from(holder.piece.len())}
fn main()->i64{var owner=Bytes.new()
read(Holder{piece:owner.view()}, {owner.push(1).unwrap()
0})}"#,
            "B002",
        ),
        (
            r#"struct Token[origin a,origin b] where origin a:b {}
fn same[origin x](value:ref Token[origin x,origin x])->void{}
fn bad[origin a,origin b](value:ref Token[origin a,origin b])->void{var copied=value
same(copied)}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Packet[origin a]{piece:ByteView[origin a]
payload:Bytes}
fn bad[origin a](packet:Packet[origin a])->ref[a] Bytes{ref packet.payload}
fn main()->i64{0}"#,
            "B003",
        ),
        (
            r#"struct Token[origin a] {}
struct Holder[origin a] { piece: ref[a] i64, token: Token[origin a] }
fn bad() -> Holder[origin static] {
    let data = 65
    let token: Token[origin static] = Token{}
    let holder = Holder { piece: ref data, token: token }
    return holder
}
fn main() -> i64 { let h = bad()
deref h.piece }
"#,
            "B003",
        ),
        (
            r#"struct Token[origin a] {}
struct Holder[origin a] { piece: ByteView[origin a], token: Token[origin a] }
fn bad() -> Holder[origin static] {
    var data = Bytes.new()
    data.push(65).unwrap()
    let token: Token[origin static] = Token{}
    let holder = Holder { piece: data.view(), token: token }
    return holder
}
fn main() -> i64 { let h = bad()
i64.from(h.piece.at(0)) }
"#,
            "B003",
        ),
        (
            r#"struct Token[origin a] {}
enum Holder[origin a] { Value(ref[a] Token[origin a]) }
fn main()->i64 {
    let token:Token[origin static]=Token{}
    let holder=Holder.Value(ref token)
    0
}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a] { payload:Bytes, piece:ByteView[origin a] }
fn main()->Result[i64,IoError] {
    var row=Row{payload:Bytes.new(),piece:b""}
    row.payload.push(65).unwrap()
    row.piece=row.payload.view()
    print_view(row.piece)?
    Ok(0)
}
"#,
            "B003",
        ),
        (
            r#"struct Row[origin a] { payload:Bytes, piece:ByteView[origin a] }
fn main()->Result[i64,IoError] {
    var row=Row{payload:Bytes.new(),piece:b""}
    row.payload.push(65).unwrap()
    row=Row{payload:Bytes.new(),piece:row.payload.view()}
    print_view(row.piece)?
    Ok(0)
}
"#,
            "B003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn whole_record_destructuring_acquires_all_fields_and_preserves_loans() {
    for source in [
        "@derive(Copy) struct Pair{a:i64,b:i64}\nfn main()->i64{let p=Pair{a:1,b:2};var Pair{b:right,a:left}=p;left=3;right+p.a+left}",
        "struct Owned{a:Bytes,b:Bytes}\nfn main()->i64{var p=Owned{a:Bytes.new(),b:Bytes.new()};let Owned{b:_,a}=move p;p=Owned{a:Bytes.new(),b:Bytes.new()};i64.from(a.len()+p.b.len())}",
        "struct Both[origin a]{p:mut[a] i64,c:mut[a] i64}\nfn main()->i64{var n=1;var m=2;let p=mut n;let c=mut m;let pair=Both{p:move p,c:move c};let Both{c:child,p:parent}=move pair;deref child=3;deref parent}",
        "struct Handle[origin a]{p:mut[a] i64}\nfn f[origin a](h:Handle[origin a])->i64{var Handle{p}=move h;var n=7;p=mut n;deref p}\nfn main()->i64{0}",
        "@derive(Copy) struct Shared[origin a]{v:ByteView[origin a]}\nfn f[origin a](h:Shared[origin a])->ByteView[origin a]{let Shared{v}=h;v}\nfn main()->i64{0}",
        "struct Dead{n:never}\nfn stop()->never{stop()}\nfn f()->i64{let Dead{n}=stop()}\nfn main()->i64{0}",
        "struct Inner{a:Bytes}\nstruct Outer{p:Inner}\nfn main()->i64{let o=Outer{p:Inner{a:Bytes.new()}};let Inner{a}=move o.p;i64.from(a.len())}",
    ] {
        check_source(source).unwrap();
    }
    for (source, code) in [
        (
            "struct Pair{a:i64,b:i64}\nfn main()->i64{let Pair{a}=Pair{a:1,b:2};a}",
            "T001",
        ),
        (
            "struct Pair{a:i64,b:i64}\nfn main()->i64{let Pair{a:x,a:y,b}=Pair{a:1,b:2};x}",
            "N001",
        ),
        (
            "struct Pair{a:i64,b:i64}\nfn main()->i64{let Pair{a:x,b:x}=Pair{a:1,b:2};x}",
            "N001",
        ),
        (
            "struct Pair{a:i64}\nfn main()->i64{let Pair{other}=Pair{a:1};0}",
            "N002",
        ),
        (
            "struct Pair{a:i64}\nfn main()->i64{let Pair{a}=1;a}",
            "T001",
        ),
        (
            "struct Owned{a:Bytes}\nfn main()->i64{let p=Owned{a:Bytes.new()};let Owned{a}=p;i64.from(a.len()+p.a.len())}",
            "B001",
        ),
        (
            "struct Owned{a:Bytes}\nfn main()->i64{let p=Owned{a:Bytes.new()};let Owned{a}=move p;i64.from(p.a.len())}",
            "B001",
        ),
        (
            "struct Owned{a:Bytes}\nfn f(p:ref Owned)->i64{let Owned{a}=move deref p;i64.from(a.len())}\nfn main()->i64{0}",
            "B001",
        ),
        (
            "struct Pair{a:i64}\nfn main()->i64{let Pair{a}=Pair{a:1};a=2;a}",
            "B004",
        ),
        (
            "struct Shared[origin a]{v:ByteView[origin a]}\nfn f()->ByteView[origin static]{let owner=Bytes.new();let h=Shared{v:owner.view()};let Shared{v}=h;v}\nfn main()->i64{0}",
            "B003",
        ),
        (
            "struct Both[origin a]{p:mut[a] i64,c:mut[a] i64}\nfn main()->i64{var n=1;let p=mut n;let c=mut deref p;let pair=Both{p:move p,c:move c};let Both{p:parent,c:child}=move pair;let read=deref parent;deref child+read}",
            "B002",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn uninhabited_operands_and_matches_preserve_structural_continuation() {
    for source in [
        "fn spin()->never{spin()}\nfn f()->i64{spin()}\nfn main()->i64{0}",
        "fn spin()->never{spin()}\nfn f()->i64{if spin(){true}else{()}}\nfn main()->i64{0}",
        "enum Empty{}\nstruct Dead{data:Bytes,n:never}\nfn f(x:Dead)->never{match x{}}\nfn g(x:ref Empty)->never{match x{}}\nfn main()->i64{0}",
        "fn f(r:Result[never,i64])->i64{match r{Err(n)=>{n},Ok(x)=>{true}}}\nfn main()->i64{f(Err(3))}",
        "fn f(r:Result[never,IoError])->Result[i64,IoError]{r?}\nfn main()->i64{0}",
        "fn f(r:Result[i64,never])->Result[i64,IoError]{Ok(r?)}\nfn main()->i64{0}",
        "fn f(r:Result[i64,never])->Result[i64,IoError]{Ok((move r)?)}\nfn main()->i64{0}",
        "struct Token[origin a]{}\nfn use_token(t:Token[origin static])->void{}\nfn main()->i64{let t=Token{};let r:Result[never,i64]=Err(0);match r{Ok(n)=>{()},Err(n)=>{()}};use_token(t);0}",
        "fn f(b:Bytes,r:Result[never,void])->i64{match r{Ok(n)=>{let moved=move b;1},Err(u)=>{0}};i64.from(b.len())}\nfn main()->i64{0}",
        "fn f(flag:bool,r:Result[never,IoError])->Result[i64,IoError]{(if flag{r}else{r})?}\nfn main()->i64{0}",
    ] {
        check_source(source).unwrap();
    }
    for (source, code) in [
        ("fn f()->never{}\nfn main()->i64{0}", "T001"),
        (
            "fn spin()->never{spin()}\nfn f()->i64{if spin(){missing}else{()}}\nfn main()->i64{0}",
            "N002",
        ),
        (
            "fn spin()->never{spin()}\nfn f()->i64{while spin(){true}}\nfn main()->i64{0}",
            "T001",
        ),
        ("fn f()->never{while true{}}\nfn main()->i64{0}", "T001"),
        ("fn main()->i64{match 1{}}", "T001"),
        (
            "fn f(r:Result[i64,never])->i64{match r{}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "fn f(r:Result[never,i64])->i64{match r{Ok(n)=>{missing},Err(n)=>{n}}}\nfn main()->i64{0}",
            "N002",
        ),
        (
            "fn f(r:Result[never,i64])->i64{match r{Ok(n)=>{true},Ok(n)=>{false},Err(n)=>{n}}}\nfn main()->i64{0}",
            "T004",
        ),
        (
            "fn take(x:List[i64])->void{}\nfn main()->i64{var x:List[never]=List[_].new();take(x);0}",
            "T001",
        ),
        (
            "fn take(r:Result[i64,void])->void{}\nfn main()->i64{let r:Result[never,void]=Err(());take(r);0}",
            "T001",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn public_contracts_preserve_opaque_nominals_without_leaking_private_types() {
    check_source("struct Hidden{n:i64}\npub struct Opaque{hidden:Hidden,pub count:i64}\npub fn make()->Opaque{Opaque{hidden:Hidden{n:3},count:1}}\nfn main()->i64{make().hidden.n}").unwrap();
    for contract in [
        "pub fn leak(value:Hidden)->i64{value.n}",
        "pub fn leak()->Hidden{Hidden{n:1}}",
        "pub fn leak(value:ref List[Hidden])->void{}",
        "pub enum Leak{Data(Result[i64,Hidden]),Empty}",
        "pub struct Leak{pub inner:ref[static] Hidden}",
    ] {
        rejects(
            &format!("struct Hidden{{n:i64}}\n{contract}\nfn main()->i64{{0}}"),
            "N003",
        );
    }
    rejects(
        "enum Hidden{Item}\npub fn leak()->List[Hidden]{List[_].new()}\nfn main()->i64{0}",
        "N003",
    );
}

#[test]
fn aggregate_calls_distinguish_shared_children_from_exclusive_suspension() {
    for fields in [
        "parent:mut[a] i64,child:ref[a] i64",
        "child:ref[a] i64,parent:mut[a] i64",
    ] {
        let types = format!("struct Pair[origin a]{{{fields}}}\n");
        let body = "var n=7;let m=2;var pair=Pair{parent:mut n,child:ref m};let child=ref deref pair.parent;";
        check_source(&format!("{types}fn read[origin a](pair:ref Pair[origin a])->i64{{deref pair.parent+deref pair.child}}\nfn main()->i64{{{body}read(ref pair)+deref child}}")).unwrap();
        for (operation, argument) in [
            (
                "fn call[origin a](pair:mut Pair[origin a])->void{}\n",
                "mut pair",
            ),
            ("fn call[origin a](pair:Pair[origin a])->void{}\n", "pair"),
        ] {
            rejects(
                &format!("{types}{operation}fn main()->i64{{{body}call({argument});deref child}}"),
                "B002",
            );
        }
    }
    // An exclusive child continues to suspend parent reads, even when the
    // aggregate call itself requests only shared access to its descriptors.
    rejects(
        "struct Pair[origin a]{parent:mut[a] i64,child:mut[a] i64}\nfn read[origin a](pair:ref Pair[origin a])->i64{deref pair.parent+deref pair.child}\nfn main()->i64{var n=7;var m=2;let pair=Pair{parent:mut n,child:mut m};let child=mut deref pair.parent;read(ref pair)+deref child}",
        "B002",
    );
}

#[test]
fn stored_record_exclusives_preserve_readonly_suspension_and_replacement() {
    let handle = "struct Handle[origin a]{p:mut[a] i64}\nfn read[origin a](h:ref Handle[origin a])->i64{deref h.p}\n";
    for body in [
        "fn main()->i64{var x=1;var h=Handle{p:mut x};let child=ref deref h.p;let n=read(ref h);n+deref child}",
        "fn main()->i64{var x=1;var y=2;var h=Handle{p:mut x};let child=mut deref h.p;h.p=mut y;deref h.p=3;deref child=4;deref child+deref h.p}",
        "fn nested[origin a,origin r](target:mut mut[r] mut[a] i64,source:mut[r] mut[a] i64)->void{deref target=move source}\nfn main()->i64{0}",
        "fn readonly[origin a](slot:ref mut[a] i64)->i64{deref deref slot}\nfn main()->i64{0}",
        "fn extract[origin a](h:Handle[origin a])->mut[a] i64{move h.p}\nfn main()->i64{0}",
        "enum Container[origin a]{Item(ref[a] Result[Handle[origin a],void]),Empty}\nfn main()->i64{0}",
        "fn allowed[origin a](v:ref Result[Handle[origin a],void])->void{}\nfn main()->i64{0}",
    ] {
        check_source(&format!("{handle}{body}")).unwrap();
    }
    for (body, code) in [
        (
            "fn bad[origin a](h:ref Handle[origin a])->void{deref h.p=1}\nfn main()->i64{0}",
            "B004",
        ),
        (
            "fn bad[origin a](h:mut Handle[origin a])->mut[a] i64{move h.p}\nfn main()->i64{0}",
            "B001",
        ),
        (
            "fn main()->i64{var x=1;let h=Handle{p:mut x};let child=mut deref h.p;let n=read(ref h);deref child=n;0}",
            "B002",
        ),
        (
            "fn take[origin a](h:Handle[origin a])->i64{deref h.p}\nfn main()->i64{var x=1;let h=Handle{p:mut x};let child=ref deref h.p;let n=take(move h);n+deref child}",
            "B002",
        ),
        (
            "fn take[origin a](h:mut Handle[origin a])->void{}\nfn main()->i64{var x=1;var h=Handle{p:mut x};let child=ref deref h.p;take(mut h);deref child}",
            "B002",
        ),
        (
            "fn main()->i64{var x=1;let h=Handle{p:mut x};let child=mut deref h.p;deref h.p=2;deref child}",
            "B002",
        ),
        (
            "struct Container[origin a]{items:List[ref[a] Handle[origin a]]}\nfn main()->i64{0}",
            "T010",
        ),
    ] {
        rejects(&format!("{handle}{body}"), code);
    }
    // Recursive postconditions describe normal returns, not termination.
    // These uses are well typed but never execute after ghost's call. Grounded
    // publication is checked separately in the authority tests.
    let ghost = "fn ghost()->Handle[origin static]{ghost()}\n";
    for body in [
        "fn main()->i64{let h=ghost();deref h.p}",
        "fn main()->i64{let h=ghost();deref h.p=1;0}",
        "fn main()->i64{let h=ghost();read(ref h)}",
        "fn take[origin a](h:Handle[origin a])->i64{deref h.p}\nfn main()->i64{take(ghost())}",
        "fn inspect[origin a](h:ref Handle[origin a])->i64{deref h.p}\nfn main()->i64{let h=ghost();inspect(ref h)}",
    ] {
        check_source(&format!("{handle}{ghost}{body}")).unwrap();
    }
    // A root reference contract does not establish the separate descriptor
    // roles inside its referent when no incoming owner supplies them.
    rejects(
        &format!(
            "{handle}fn ghost()->ref[static] Handle[origin static]{{ghost()}}\nfn main()->i64{{deref ghost().p}}"
        ),
        "B002",
    );
    check_source(
        "struct Row[origin a]{v:ByteView[origin a]}\nfn ghost()->mut[static] Row[origin static]{ghost()}\nfn main()->i64{i64.from(ghost().v.len())}",
    ).unwrap();
    // The finite alternative supplies an actual input. The other alternative
    // promises validity if it returns, without establishing extra DATA facts.
    check_source(&format!(
        "{handle}{ghost}fn mix(p:mut[static] i64,flag:bool)->i64{{let h=if flag{{ghost()}}else{{Handle{{p:move p}}}};deref h.p}}\nfn main()->i64{{0}}"
    )).unwrap();
    let replace = "fn rebind[origin slot,origin a](h:mut[slot] Handle[origin a],p:mut[a] i64)->mut[slot] i64{h.p=move p;mut deref h.p}\n";
    check_source(&format!("{handle}{replace}fn main()->i64{{0}}")).unwrap();
    let source = format!(
        "{handle}{replace}fn main()->i64{{var x=1;var y=2;var h=Handle{{p:mut x}};let child=rebind(mut h,mut y);deref h.p=3;deref child}}"
    );
    let error = check_source(&source)
        .err()
        .expect("live child must suspend field access");
    assert_eq!(error.code, "B002", "{}\n{source}", error.message);
    assert_eq!(&source[error.span.start..error.span.end], "deref h.p");
    assert!(error.span.start >= source.find("fn main").unwrap());
    rejects(
        &format!(
            "{handle}fn bad[origin a](h:ref Handle[origin a])->mut[a] i64{{mut deref h.p}}\nfn main()->i64{{0}}"
        ),
        "B004",
    );
    let pair = "struct Pair[origin a]{parent:mut[a] i64,child:mut[a] i64}\n";
    let relocate = "var x=1;let parent=mut x;let child=mut deref parent;let pair=Pair{parent:move parent,child:move child};";
    rejects(&format!("{pair}fn main()->i64{{{relocate}0}}"), "B002");
    rejects(
        &format!(
            "{pair}fn take[origin a](p:Pair[origin a])->void{{}}\nfn main()->i64{{{relocate}take(move pair);0}}"
        ),
        "B002",
    );
}
