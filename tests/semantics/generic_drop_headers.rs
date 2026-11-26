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
        ("struct G[T]{n:i64}", "T", "G[i64]"),
        ("struct G[T]{value:T}", "T", "G[List[T]]"),
        ("struct G[T]{value:T}", "T,U", "G[T]"),
        ("enum G[T]{Value(T),Empty}", "T", "G[bool]"),
        (
            "struct G[origin a,origin b]{n:i64}",
            "origin x,origin y",
            "G[origin x,origin x]",
        ),
        (
            "struct G[T,origin a]{value:T}",
            "T,origin a",
            "G[T,origin static]",
        ),
    ] {
        rejects(
            &format!(
                "{declaration}\nimpl[{binders}] Drop for {target}{{fn drop(self:mut {target})->void{{}}}}\nfn main()->i64{{0}}"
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
struct Log{{n:i64}}
impl Drop for Log{{fn drop(self:mut Log)->void{{let _=print_i64(self.n)}}}}
struct G[T]{{value:T}}
type RequireCopy[T:Copy,U]=U
type CopyG[T]=RequireCopy[T,G[T]]
type CopyResultG[T]=RequireCopy[Result[T,void],G[T]]
impl[T] Drop for {target}{{fn drop(self:mut {receiver})->void{{let duplicate=self.value}}}}
fn main()->i64{{let guard=G{{value:Log{{n:42}}}};0}}
"#
            ),
            "Copy requirement",
        );
    }
}

#[test]
fn erased_nominal_alias_arguments_cannot_hide_requirements() {
    for (target, receiver) in [
        ("Gated[T,origin a]", "G[T,origin a]"),
        ("G[T,origin a]", "Gated[T,origin a]"),
    ] {
        for (gate, message) in [
            ("T:Copy", "Copy requirement"),
            ("T:origin a", "requirement"),
        ] {
            rejects(
                &format!(
                    "struct G[T,origin a]{{value:T}}\nstruct Gate[T,origin a] where {gate}{{value:T}}\ntype Erase[X,U]=U\ntype Gated[T,origin a]=Erase[Gate[T,origin a],G[T,origin a]]\nimpl[T,origin a] Drop for {target}{{fn drop(self:mut {receiver})->void{{}}}}\nfn main()->i64{{0}}"
                ),
                message,
            );
        }
    }
}

#[test]
fn aliases_cannot_introduce_type_or_origin_outlives_assumptions() {
    for requirement in ["T:origin a", "origin a:static"] {
        for (target, receiver) in [
            ("LongG[T,origin a]", "G[T,origin a]"),
            ("G[T,origin a]", "LongG[T,origin a]"),
        ] {
            rejects(
                &format!(
                    "struct G[T,origin a]{{value:T}}\ntype LongG[T,origin a]=G[T,origin a] where {requirement}\nimpl[T,origin a] Drop for {target}{{fn drop(self:mut {receiver})->void{{}}}}\nfn main()->i64{{0}}"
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
struct G[T,origin a,origin b] where origin a:b {n:i64}
impl[T,origin a,origin b] Drop for G[T,origin a,origin b]{fn drop(self:mut G[T,origin a,origin b])->void{}}
struct H[origin a,T,origin b] where origin a:b {n:i64}
impl[origin y,T,origin x] Drop for H[origin x,T,origin y]{fn drop(self:mut H[origin x,T,origin y])->void{}}
enum Pair[A,origin a,B,origin b] where origin a:b {First(A),Second(B),Empty}
type Renamed[X,origin x,Y,origin y]=Pair[Y,origin y,X,origin x] where origin y:x
impl[origin q,U,origin p,T] Drop for Renamed[U,origin q,T,origin p]{
    fn drop(self:mut Pair[T,origin p,U,origin q])->void{}
}
fn main()->i64{0}
"#,
    )
    .unwrap();
}

#[test]
fn structural_nominal_bounds_survive_mixed_and_permuted_drop_headers() {
    check_source(
        r#"
struct W[T,origin a]{view:ByteView[origin a]}
struct G[T,origin a,origin b] where W[T,origin a]:origin b {value:T}
impl[T,origin a,origin b] Drop for G[T,origin a,origin b]{fn drop(self:mut G[T,origin a,origin b])->void{}}
enum H[origin a,T,origin b] where W[T,origin a]:origin b {Value(T),Empty}
type Same[U,origin x,origin y]=H[origin x,U,origin y] where origin x:y
impl[origin y,U,origin x] Drop for Same[U,origin x,origin y]{
    fn drop(self:mut Same[U,origin x,origin y])->void{}
}
fn main()->i64{0}
"#,
    )
    .unwrap();
}

#[test]
fn structural_nominal_bounds_do_not_admit_alias_strengthening() {
    for (requirement, message) in [
        ("origin y:x", "Drop cannot add bounds"),
        ("U:origin y", "requirement"),
    ] {
        for (target, receiver) in [
            ("Strong[U,origin x,origin y]", "G[U,origin x,origin y]"),
            ("G[U,origin x,origin y]", "Strong[U,origin x,origin y]"),
        ] {
            rejects(
                &format!(
                    "struct W[T,origin a]{{view:ByteView[origin a]}}\nstruct G[T,origin a,origin b] where W[T,origin a]:origin b {{value:T}}\ntype Strong[U,origin x,origin y]=G[U,origin x,origin y] where {requirement}\nimpl[origin y,U,origin x] Drop for {target}{{fn drop(self:mut {receiver})->void{{}}}}\nfn main()->i64{{0}}"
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
struct G[T,origin a,origin b,origin c] where origin a:b,origin b:c {n:i64}
type Equivalent[T,origin x,origin y,origin z]=G[T,origin z,origin y,origin x] where origin z:y,origin y:x,origin z:x
impl[origin x,T,origin z,origin y] Drop for Equivalent[T,origin x,origin y,origin z]{
    fn drop(self:mut Equivalent[T,origin x,origin y,origin z])->void{}
}
fn main()->i64{0}
"#,
    )
    .unwrap();
    for (target, receiver) in [
        ("Strong[T,origin x,origin y]", "G[T,origin y,origin x]"),
        ("G[T,origin y,origin x]", "Strong[T,origin x,origin y]"),
    ] {
        rejects(
            &format!(
                "struct G[T,origin a,origin b] where origin a:b{{n:i64}}\ntype Strong[T,origin x,origin y]=G[T,origin y,origin x] where origin x:y\nimpl[origin x,T,origin y] Drop for {target}{{fn drop(self:mut {receiver})->void{{}}}}\nfn main()->i64{{0}}"
            ),
            "Drop cannot add bounds",
        );
    }
}

#[test]
fn aliases_may_restate_nominal_copy_and_type_outlives_requirements() {
    check_source(
        r#"
struct G[T:Copy,origin a] where T:origin a {value:T}
struct Requirements[T:Copy,origin a] where T:origin a {value:T}
type Erase[X,U]=U
type Same[T:Copy,origin a]=Erase[Requirements[T,origin a],G[T,origin a]] where T:origin a
impl[origin x,U] Drop for Same[U,origin x]{
    fn drop(self:mut Same[U,origin x])->void{let duplicate=self.value}
}
@derive(Copy) struct Wrapper[T]{value:T}
struct H[T] where Wrapper[T]:Copy {value:T}
type SameH[T]=H[T] where Result[T,void]:Copy
impl[T] Drop for SameH[T]{fn drop(self:mut SameH[T])->void{let duplicate=self.value}}
fn main()->i64{let guard=G[i64,origin static]{value:42};0}
"#,
    )
    .unwrap();
}

#[test]
fn ordinary_generic_drop_keeps_affine_fields_and_fresh_receiver_validity() {
    check_source(
        r#"
struct Log{n:i64}
impl Drop for Log{fn drop(self:mut Log)->void{let _=print_i64(self.n)}}
struct G[T]{value:T}
type Same[T]=G[T]
impl[T] Drop for Same[T]{fn drop(self:mut Same[T])->void{}}
fn main()->i64{
    let n=7
    let borrowed=G{value:ref n}
    let affine=G{value:Log{n:42}}
    0
}
"#,
    )
    .unwrap();
    let error = check_source(
        "struct G[T]{value:T}\nimpl[T] Drop for G[T]{fn drop(self:mut G[T])->void{let duplicate=self.value}}\nfn main()->i64{0}",
    )
    .err()
    .expect("unknown T cannot be copied out of borrowed storage");
    assert_eq!(error.code, "B001", "{error:?}");
    assert!(error.message.contains("borrowed storage"), "{error:?}");
}
