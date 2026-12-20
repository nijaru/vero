use serde_json::Value;
use vero::diag::SourceMap;
use vero::syntax::{self, ast};

pub fn check(text: &str) {
    let mut sources = SourceMap::default();
    let file = sources
        .add(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("edit.vro"),
            None,
            text.into(),
        )
        .unwrap();
    let errors = match ast::File::parse_recovering(text, file) {
        Ok((_, errors)) => errors,
        Err(error) => vec![error],
    };
    match syntax::parse(text, file) {
        Ok(_) => {
            assert!(errors.is_empty(), "{text:?}: {errors:?}");
            let formatted = syntax::format(text, file).unwrap();
            assert_eq!(
                syntax::format(&formatted, file).unwrap(),
                formatted,
                "{text:?}"
            );
        }
        Err(error) => {
            let first = errors
                .first()
                .unwrap_or_else(|| panic!("editor accepted {text:?}"));
            assert_eq!(
                (&first.code, first.primary),
                (&error.code, error.primary),
                "{text:?}"
            );
            assert!(syntax::format(text, file).is_err(), "{text:?}");
        }
    }
    for error in errors {
        for span in error
            .primary
            .iter()
            .chain(error.related.iter().map(|(span, _)| span))
        {
            assert_eq!(span.file, file);
            assert!(
                text.get(span.start as usize..span.end as usize).is_some(),
                "{span:?} in {text:?}"
            );
        }
        assert!(!error.render_human(&sources).is_empty());
        serde_json::from_str::<Value>(&error.render_json_line(&sources)).unwrap();
    }
}
