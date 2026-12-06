use zed_extension_api as zed;

struct VeroExtension;

impl zed::Extension for VeroExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let command = worktree.which("vero").ok_or_else(|| {
            "Put the Vero binary on Zed's worktree PATH to use vero lsp.".to_owned()
        })?;
        Ok(zed::Command {
            command,
            args: vec!["lsp".into()],
            env: worktree.shell_env(),
        })
    }
}

zed::register_extension!(VeroExtension);
