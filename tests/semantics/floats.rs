use crate::support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn floating_literals_share_whole_function_constraints_without_runtime_casts() {
    for source in [
        "fn use32(n:f32)->void{()}\nfn main()->i64{let n=1;use32(n);0}",
        "fn use32(n:f32)->void{()}\nfn main()->i64{var n=1;let copy=n;n=2.0;use32(copy);use32(n);0}",
        "fn use32(n:ref f32)->void{()}\nfn main()->i64{let n=1.25;use32(ref n);0}",
        "fn use32(n:f32)->void{()}\nfn main()->i64{let n=1e-1000;loop{use32(n);break};0}",
        "fn main()->i64{let n:f32=-(-0.0);let m:f64=1_0.2_5e+0_2;let _=n<0.0;let _=m==1025;0}",
        "type Small=f32\nstruct Pair{a:Small,b:f64}\nfn main()->i64{let p=Pair{a:1.5,b:2};let Pair{a,b}=p;var xs:List[Small]=List[_].new();xs.try_push(a).unwrap();let _=xs[0]==a;0}",
        "fn main()->i64{let a:f32=0xffff_ffff_ffff_ffff_ffff_ffff;let b:f64=0b10000000000000000000000000000000000000000000000000000000000000000000000;let _=a>0.0;let _=b>0.0;0}",
        "type Small=f32\nfn main()->i64{let _=Small.NAN;let _=-f64.INFINITY;0}",
        // One below the mathematical F32 overflow midpoint. A binary64
        // intermediate rounds it to that midpoint and incorrectly rejects it.
        "fn main()->i64{let n:f32=340282356779733661637539395458142568447;0}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
    }
    for source in [
        "fn use32(n:f32)->void{()}\nfn use64(n:f64)->void{()}\nfn main()->i64{let n=1.0;use32(n);use64(n);0}",
        "fn use64(n:f64)->void{()}\nfn main()->i64{let n:f32=1;use64(n);0}",
        "fn main()->i64{let n:f32=1.0;let m:f64=2.0;let _=n+m;0}",
        "fn main()->i64{let n:f32=1.0;let _=n%2;0}",
        "fn main()->i64{let n:f32=1.0;let _=n<<1;0}",
        "fn main()->i64{let n:i64=1;let _=n<<1.0;0}",
        "fn main()->i64{let n:i64=1;let _=n>>1e3;0}",
        "fn main()->i64{let n:f32=1.0;let _=~n;0}",
        "fn main()->i64{let n:f32=1.0;let _=n.wrapping_add(1);0}",
        "fn main()->i64{let n:i64=1;let _=n.mul_add(2,3);0}",
        "fn main()->i64{let n=1.0;let _=n==true;0}",
        "fn main()->i64{let n:i64=1.0;0}",
        "fn main()->i64{let n:f32=1e39;0}",
        "fn main()->i64{let n:f64=1e309;0}",
        "fn main()->i64{let n:f32=0x100000000000000000000000000000000;0}",
        "fn main()->i64{if false{let n:f32=1e39};0}",
        "fn stop()->never{loop{}}\nfn eat(a:i64,b:f32)->i64{a}\nfn use64(n:f64)->void{()}\nfn main()->i64{let n=1.0;if true{eat(stop(),n)}else{use64(n);0}}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{}: {source}", error.message);
    }
    for spelling in [".5", "1.", "1e", "1e+", "1.0e_2", "1._0", "1.0_f32"] {
        let source = format!("fn main()->i64{{let n={spelling};0}}");
        assert!(check_source(&source).is_err(), "accepted: {source}");
    }
}

#[test]
fn selected_formats_round_directly_and_execute_ieee_values_without_fusion() {
    let directory = Directory::new();
    let mut source = String::from(
        "import std.process\nfn main()->Result[i64,IoError]{\nlet delta:f32=if process.args().get(0).ok_or(IoError.Argument)?.len()==1{0.0}else{1.0}\n",
    );
    let mut assertions = Vec::new();
    source.push_str("let halfway:f32=1.0000000596046448+delta\nlet even:f32=1.000000059604644775390625\nlet below:f32=1.0000000596046447\nlet large:f32=0x10000000000000000000000000+delta\n");
    source.push_str(&format!("let binary:f32=0b1{}\n", "0".repeat(100)));
    assertions.extend([
        "halfway==1.00000011920928955078125",
        "even==1.0",
        "below==1.0",
        "large==1267650600228229401496703205376",
        "binary==large",
    ]);
    source.push_str("let default=16777216.0\nlet sum=default+1.0\n");
    assertions.push("sum>default");
    for (kind, normal, subnormal, a, b) in [
        (
            "f32",
            "1.17549435082228750796873653722224568e-38",
            "5.87747175411143753984368268611122839e-39",
            "1.00000011920928955078125",
            "0.99999988079071044921875",
        ),
        (
            "f64",
            "2.2250738585072014e-308",
            "1.1125369292536007e-308",
            "1.0000000000000002220446049250313080847263336181640625",
            "0.9999999999999997779553950749686919152736663818359375",
        ),
    ] {
        source.push_str(&format!("{{let zero:{kind}=if process.args().get(0).ok_or(IoError.Argument)?.len()==1{{0.0}}else{{1.0}}\nlet x:{kind}=1.25+zero\nlet y:{kind}=-2.5\nlet negative_zero:{kind}=-(1e-9999)\nlet inf:{kind}=1.0/negative_zero\nlet nan:{kind}=0.0/zero\nlet tiny:{kind}={normal}/2.0\nlet a:{kind}={a}+zero\nlet b:{kind}={b}\nlet unfused=a*b-1.0\nlet fused=a.mul_add(b,-1.0)\n"));
        for condition in [
            "x+y == -1.25",
            "x-y == 3.75",
            "x*y == -3.125",
            "x/y == -0.5",
            "-x == -1.25",
            "inf<0.0",
            "nan!=nan",
            "not (nan==nan)",
            "not nan < 0.0",
            "not (nan<=0.0)",
            "not (nan>0.0)",
            "not (nan>=0.0)",
            "negative_zero==zero",
            "unfused==0.0",
            "fused<0.0",
        ] {
            source.push_str(&format!(
                "if {condition}{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"
            ));
        }
        let inverse_fused = if kind == "f32" {
            "70368744177664"
        } else {
            "20282409603651670423947251286016"
        };
        source.push_str(&format!(
            "if fused==-(1.0/{inverse_fused}){{print_i64(1)?;}}else{{print_i64(0)?;}}\n"
        ));
        source.push_str(&format!(
            "if tiny=={subnormal} and tiny>0.0{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"
        ));
        source.push_str(&format!("if {kind}.INFINITY>0.0 and {kind}.NAN!={kind}.NAN{{print_i64(1)?;}}else{{print_i64(0)?;}}\n}}\n"));
    }
    for condition in &assertions {
        source.push_str(&format!(
            "if {condition}{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"
        ));
    }
    source.push_str("Ok(0)\n}");
    let binary = directory.build(&source, "ieee");
    let output = Command::new(binary).arg("A").output().unwrap();
    expect(
        &output,
        0,
        "1\n".repeat(36 + assertions.len()).as_bytes(),
        b"",
    );
}

#[test]
fn floats_keep_native_layout_calls_alias_privacy_and_receiver_snapshots() {
    let directory = Directory::new();
    directory.write("library.vro", "pub type Small=f32\ntype Hidden=f64\n@derive(Copy)\npub struct Row{pub a:f32,pub b:f64}\npub fn row(a:f32,b:f64)->Row{Row{a:a,b:b}}\npub fn echo(x:f32)->f32{x}\npub fn change(x:mut f32)->f32{deref x=4.0;1.0}\npub fn success(x:f32)->Result[f32,IoError]{Ok(x)}\n");
    let source = "import \"library.vro\" as lib\nfn main()->Result[i64,IoError]{\nvar n:lib.Small=2.0\nlet snapshot=n.mul_add(lib.change(mut n),0.0)\nlet row=lib.row(lib.echo(snapshot),3.0)\nvar rows:List[lib.Row]=List[_].new()\nrows.try_push(row).unwrap()\nlet copy=rows[0]\nlet lib.Row{a,b}=copy\nlet r:Result[f32,IoError]=lib.success(a)\nlet r_copy=r\nlet value=r_copy?\nif snapshot==2.0 and n==4.0 and value==2.0 and b==3.0{print_i64(1)?;}else{print_i64(0)?;}\nlet _=r\nif lib.Small.INFINITY>0.0 and lib.Small.NAN!=lib.Small.NAN{print_i64(1)?;}else{print_i64(0)?;}\nOk(0)\n}";
    let binary = directory.build(source, "layouts");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n1\n", b"");
    let hidden = directory.write(
        "private.vro",
        "import \"library.vro\" as lib\nfn main()->i64{let _=lib.Hidden.INFINITY;0}",
    );
    let error = vero::compile(&hidden).err().expect("private prefix");
    assert!(error.contains("N003"), "{error}");
}
