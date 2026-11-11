use vero::check_source;

fn rejects(source: &str, message: &str) {
    let error = check_source(source).err().expect("invalid Drop header");
    assert_eq!(error.code, "T001", "{source}: {error:?}");
    assert!(error.message.contains(message), "{source}: {error:?}");
}

#[test]
fn drop_targets_must_bijectively_cover_type_and_origin_binders() {
    for (declaration, binders, target) in [
        ("struct Pair[A,B]{first:A,second:B}", "T,U", "Pair[T,T]"),
        ("struct G[T]{n:I64}", "T", "G[I64]"),
        ("struct G[T]{value:T}", "T", "G[List[T]]"),
        ("struct G[T]{value:T}", "T,U", "G[T]"),
        ("enum G[T]{Value(T),Empty}", "T", "G[Bool]"),
        ("struct G['a,'b]{n:I64}", "'x,'y", "G['x,'x]"),
        ("struct G[T,'a]{value:T}", "T,'a", "G[T,'static]"),
    ] {
        rejects(
            &format!(
                "{declaration}\nimpl[{binders}] Drop for {target}{{fn drop(self:&mut {target})->void{{}}}}\nfn main()->I64{{0}}"
            ),
            "Drop must cover every nominal instantiation",
        );
    }
}

#[test]
fn aliases_cannot_introduce_copy_assumptions_in_targets_or_receivers() {
    for (target, receiver) in [
        ("CopyG[T]", "G[T]"),
        ("G[T]", "CopyG[T]"),
        ("CopyResultG[T]", "G[T]"),
        ("G[T]", "CopyResultG[T]"),
    ] {
        rejects(
            &format!(
                r#"
struct Log{{n:I64}}
impl Drop for Log{{fn drop(self:&mut Log)->void{{let _=print_i64(self.n)}}}}
struct G[T]{{value:T}}
type RequireCopy[T:Copy,U]=U
type CopyG[T]=RequireCopy[T,G[T]]
type CopyResultG[T]=RequireCopy[Result[T,void],G[T]]
impl[T] Drop for {target}{{fn drop(self:&mut {receiver})->void{{let duplicate=self.value}}}}
fn main()->I64{{let guard=G{{value:Log{{n:42}}}};0}}
"#
            ),
            "Copy requirement",
        );
    }
}

#[test]
fn erased_nominal_alias_arguments_cannot_hide_requirements() {
    for (target, receiver) in [("Gated[T,'a]", "G[T,'a]"), ("G[T,'a]", "Gated[T,'a]")] {
        for (gate, message) in [("T:Copy", "Copy requirement"), ("T:'a", "requirement")] {
            rejects(
                &format!(
                    "struct G[T,'a]{{value:T}}\nstruct Gate[T,'a] where {gate}{{value:T}}\ntype Erase[X,U]=U\ntype Gated[T,'a]=Erase[Gate[T,'a],G[T,'a]]\nimpl[T,'a] Drop for {target}{{fn drop(self:&mut {receiver})->void{{}}}}\nfn main()->I64{{0}}"
                ),
                message,
            );
        }
    }
}

#[test]
fn aliases_cannot_introduce_type_or_origin_outlives_assumptions() {
    for requirement in ["T:'a", "'a:'static"] {
        for (target, receiver) in [("LongG[T,'a]", "G[T,'a]"), ("G[T,'a]", "LongG[T,'a]")] {
            rejects(
                &format!(
                    "struct G[T,'a]{{value:T}}\ntype LongG[T,'a]=G[T,'a] where {requirement}\nimpl[T,'a] Drop for {target}{{fn drop(self:&mut {receiver})->void{{}}}}\nfn main()->I64{{0}}"
                ),
                if requirement.starts_with('T') {
                    "requirement"
                } else {
                    "Drop cannot add bounds"
                },
            );
        }
    }
}

#[test]
fn mixed_parameters_use_nominal_origin_indices_and_allow_permutations() {
    check_source(
        r#"
struct G[T,'a,'b] where 'a:'b {n:I64}
impl[T,'a,'b] Drop for G[T,'a,'b]{fn drop(self:&mut G[T,'a,'b])->void{}}
struct H['a,T,'b] where 'a:'b {n:I64}
impl['y,T,'x] Drop for H['x,T,'y]{fn drop(self:&mut H['x,T,'y])->void{}}
enum Pair[A,'a,B,'b] where 'a:'b {First(A),Second(B),Empty}
type Renamed[X,'x,Y,'y]=Pair[Y,'y,X,'x] where 'y:'x
impl['q,U,'p,T] Drop for Renamed[U,'q,T,'p]{
    fn drop(self:&mut Pair[T,'p,U,'q])->void{}
}
fn main()->I64{0}
"#,
    )
    .unwrap();
}

#[test]
fn structural_nominal_bounds_survive_mixed_and_permuted_drop_headers() {
    check_source(
        r#"
struct W[T,'a]{view:ByteView['a]}
struct G[T,'a,'b] where W[T,'a]:'b {value:T}
impl[T,'a,'b] Drop for G[T,'a,'b]{fn drop(self:&mut G[T,'a,'b])->void{}}
enum H['a,T,'b] where W[T,'a]:'b {Value(T),Empty}
type Same[U,'x,'y]=H['x,U,'y] where 'x:'y
impl['y,U,'x] Drop for Same[U,'x,'y]{
    fn drop(self:&mut Same[U,'x,'y])->void{}
}
fn main()->I64{0}
"#,
    )
    .unwrap();
}

#[test]
fn structural_nominal_bounds_do_not_admit_alias_strengthening() {
    for (requirement, message) in [("'y:'x", "Drop cannot add bounds"), ("U:'y", "requirement")] {
        for (target, receiver) in [
            ("Strong[U,'x,'y]", "G[U,'x,'y]"),
            ("G[U,'x,'y]", "Strong[U,'x,'y]"),
        ] {
            rejects(
                &format!(
                    "struct W[T,'a]{{view:ByteView['a]}}\nstruct G[T,'a,'b] where W[T,'a]:'b {{value:T}}\ntype Strong[U,'x,'y]=G[U,'x,'y] where {requirement}\nimpl['y,U,'x] Drop for {target}{{fn drop(self:&mut {receiver})->void{{}}}}\nfn main()->I64{{0}}"
                ),
                message,
            );
        }
    }
}

#[test]
fn permuted_alias_bounds_must_be_implied_not_strengthened() {
    check_source(
        r#"
struct G[T,'a,'b,'c] where 'a:'b,'b:'c {n:I64}
type Equivalent[T,'x,'y,'z]=G[T,'z,'y,'x] where 'z:'y,'y:'x,'z:'x
impl['x,T,'z,'y] Drop for Equivalent[T,'x,'y,'z]{
    fn drop(self:&mut Equivalent[T,'x,'y,'z])->void{}
}
fn main()->I64{0}
"#,
    )
    .unwrap();
    for (target, receiver) in [
        ("Strong[T,'x,'y]", "G[T,'y,'x]"),
        ("G[T,'y,'x]", "Strong[T,'x,'y]"),
    ] {
        rejects(
            &format!(
                "struct G[T,'a,'b] where 'a:'b{{n:I64}}\ntype Strong[T,'x,'y]=G[T,'y,'x] where 'x:'y\nimpl['x,T,'y] Drop for {target}{{fn drop(self:&mut {receiver})->void{{}}}}\nfn main()->I64{{0}}"
            ),
            "Drop cannot add bounds",
        );
    }
}

#[test]
fn aliases_may_restate_nominal_copy_and_type_outlives_requirements() {
    check_source(
        r#"
struct G[T:Copy,'a] where T:'a {value:T}
struct Requirements[T:Copy,'a] where T:'a {value:T}
type Erase[X,U]=U
type Same[T:Copy,'a]=Erase[Requirements[T,'a],G[T,'a]] where T:'a
impl['x,U] Drop for Same[U,'x]{
    fn drop(self:&mut Same[U,'x])->void{let duplicate=self.value}
}
#[copy] struct Wrapper[T]{value:T}
struct H[T] where Wrapper[T]:Copy {value:T}
type SameH[T]=H[T] where Result[T,void]:Copy
impl[T] Drop for SameH[T]{fn drop(self:&mut SameH[T])->void{let duplicate=self.value}}
fn main()->I64{let guard=G[I64,'static]{value:42};0}
"#,
    )
    .unwrap();
}

#[test]
fn ordinary_generic_drop_keeps_affine_fields_and_fresh_receiver_validity() {
    check_source(
        r#"
struct Log{n:I64}
impl Drop for Log{fn drop(self:&mut Log)->void{let _=print_i64(self.n)}}
struct G[T]{value:T}
type Same[T]=G[T]
impl[T] Drop for Same[T]{fn drop(self:&mut Same[T])->void{}}
fn main()->I64{
    let n=7
    let borrowed=G{value:&n}
    let affine=G{value:Log{n:42}}
    0
}
"#,
    )
    .unwrap();
    let error = check_source(
        "struct G[T]{value:T}\nimpl[T] Drop for G[T]{fn drop(self:&mut G[T])->void{let duplicate=self.value}}\nfn main()->I64{0}",
    )
    .err()
    .expect("unknown T cannot be copied out of borrowed storage");
    assert_eq!(error.code, "B001", "{error:?}");
    assert!(error.message.contains("borrowed storage"), "{error:?}");
}
