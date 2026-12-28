pub fn observe(file: &vero::syntax::ast::File) -> serde_json::Value {
    file.recovery.observe()
}
