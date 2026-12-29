//! LLVM 23 owns the index, parallel backend and native object cache. Neither
//! the system linker nor Vero's IR-only cache may consume ThinLTO objects as
//! if they were independent of the other modules.
use super::{Path, PathBuf, Runtime, execute, fs, resolve, write};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::process::Command;

pub(super) fn compile(
    runtime: &Runtime<'_>,
    directory: &Path,
    bitcode: &[PathBuf],
    cache: Option<&crate::cache::Native<'_>>,
) -> Result<Vec<PathBuf>, String> {
    // Use generated basenames: resolution arguments are comma-delimited and
    // module identifiers must not include the random staging directory.
    let names: Vec<_> = bitcode
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    let tool = resolve(&runtime.tools.program("llvm-lto2")).ok_or("cannot locate llvm-lto2")?;
    let command = || {
        let mut cmd = Command::new(&tool);
        cmd.current_dir(directory);
        cmd
    };
    let output = execute(
        command().arg("dump-symtab").args(&names),
        "ThinLTO symbol reader",
    )?;
    let symbols = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    let main = if runtime.triple.contains("apple") {
        "_main"
    } else {
        "main"
    };
    let resolutions = resolve_symbols(&names, &symbols, main)?;
    let mut run = command();
    run.args(["run", "-O2", "-o", "native.o"]).args(&names);
    if let Some(cache) = cache {
        let dir = cache.thinlto_dir();
        if fs::create_dir_all(&dir).is_ok()
            && let Ok(dir) = dir.canonicalize()
        {
            run.arg("--cache-dir").arg(dir);
        }
    }
    write(&directory.join("resolutions.rsp"), &resolutions)?;
    execute(run.arg("@resolutions.rsp"), "LLVM ThinLTO")?;
    if let Some(cache) = cache {
        cache.prune_cgus(true);
    }
    // Task zero is reserved for regular LTO. Only native objects go to ld.
    (1..=names.len())
        .map(|i| {
            let object = directory.join(format!("native-{i}.o"));
            fs::rename(directory.join(format!("native.o.{i}")), &object)
                .map_err(|e| format!("missing ThinLTO object {i}: {e}"))?;
            Ok(object)
        })
        .collect()
}

fn resolve_symbols(names: &[&str], symbols: &str, main: &str) -> Result<String, String> {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Strength {
        Weak,
        Common,
        Strong,
    }
    let mut inputs = Vec::new();
    let mut definitions = BTreeMap::new();
    let mut files = names.iter();
    let mut current = None;
    for line in symbols.lines() {
        if line.starts_with("version: ") {
            current = files.next();
            continue;
        }
        // LLVM 23 prints eight flag columns (visibility, undefined, ...)
        // followed by the linker spelling, including the Mach-O prefix.
        let Some((flags, name)) = line.split_once(' ') else {
            continue;
        };
        if flags.len() != 8 || !matches!(flags.as_bytes()[0], b'D' | b'H' | b'P') {
            continue;
        }
        let file = current.ok_or("unexpected ThinLTO symbol table")?;
        if flags.as_bytes()[1] != b'U' {
            let strength = if flags.contains('C') {
                Strength::Common
            } else if flags.contains('W') {
                Strength::Weak
            } else {
                Strength::Strong
            };
            if let Some((Strength::Strong, _)) = definitions.get(name)
                && strength == Strength::Strong
            {
                return Err(format!("duplicate ThinLTO definition: {name}"));
            }
            if definitions
                .get(name)
                .is_none_or(|(prior, _)| strength > *prior)
            {
                definitions.insert(name, (strength, inputs.len()));
            }
        }
        inputs.push((file, name));
    }
    if files.next().is_some() || !definitions.contains_key(main) {
        return Err("incomplete ThinLTO symbol tables".into());
    }
    // One resolution per symbol can exceed ARG_MAX on large applications.
    let mut resolutions = String::new();
    for (i, (file, name)) in inputs.into_iter().enumerate() {
        let flags = match definitions.get(name) {
            Some((_, winner)) if *winner == i && name == main => "plx",
            Some((_, winner)) if *winner == i => "pl",
            Some(_) => "l",
            None => "",
        };
        writeln!(resolutions, "-r={file},{name},{flags}").unwrap();
    }
    Ok(resolutions)
}

#[test]
fn strongest_definition_prevails_once() {
    let resolve = |a, b| {
        resolve_symbols(
            &["a", "b"],
            &format!("version: 4\nD------X main\n{a} f\nversion: 4\n{b} f"),
            "main",
        )
    };
    let strong = "D------X";
    assert!(resolve(strong, strong).unwrap_err().contains("duplicate"));
    for weak in ["D--W---X", "D-C-----"] {
        assert!(
            resolve(weak, weak)
                .unwrap()
                .ends_with("-r=a,f,pl\n-r=b,f,l\n")
        );
        assert!(
            resolve(strong, weak)
                .unwrap()
                .ends_with("-r=a,f,pl\n-r=b,f,l\n")
        );
        assert!(
            resolve(weak, strong)
                .unwrap()
                .ends_with("-r=a,f,l\n-r=b,f,pl\n")
        );
    }
}
