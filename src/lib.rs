use std::fs;
use zed_extension_api::{
    self as zed, Architecture, DownloadedFileType, LanguageServerId,
    LanguageServerInstallationStatus as Status, Os, Result, serde_json::Value,
    settings::LspSettings,
};

const SERVER: &str = "abnf-language-server";
const REPOSITORY: &str = "https://github.com/Ganji00/zed-abnf";
/// The server is released together with the extension, under the same version.
/// Once it is downloaded, startup needs no network.
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct AbnfExtension;

impl zed::Extension for AbnfExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let binary = LspSettings::for_worktree(SERVER, worktree)
            .ok()
            .and_then(|settings| settings.binary);
        let (path, arguments) = match binary {
            Some(binary) => (binary.path, binary.arguments),
            None => (None, None),
        };
        let command = match path.or_else(|| worktree.which(SERVER)) {
            Some(path) => path,
            None => installed_server(id)?,
        };
        Ok(zed::Command {
            command,
            args: arguments.unwrap_or_default(),
            env: Vec::new(),
        })
    }

    fn language_server_initialization_options(
        &mut self,
        _: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<Value>> {
        Ok(LspSettings::for_worktree(SERVER, worktree)?.initialization_options)
    }
}

/// The path of the downloaded server, after downloading it if needed.
fn installed_server(id: &LanguageServerId) -> Result<String> {
    let (os, architecture) = zed::current_platform();
    let architecture = match architecture {
        Architecture::Aarch64 => "aarch64",
        Architecture::X8664 => "x86_64",
        Architecture::X86 => {
            return Err(format!(
                "there is no {SERVER} build for 32-bit x86. Build it from source and put it on your PATH"
            ));
        }
    };
    let (platform, archive, file_type, executable) = match os {
        Os::Mac => ("apple-darwin", "tar.gz", DownloadedFileType::GzipTar, ""),
        Os::Linux => (
            "unknown-linux-musl",
            "tar.gz",
            DownloadedFileType::GzipTar,
            "",
        ),
        Os::Windows => ("pc-windows-msvc", "zip", DownloadedFileType::Zip, ".exe"),
    };

    let directory = format!("{SERVER}-{VERSION}");
    let path = format!("{directory}/{SERVER}{executable}");
    if fs::metadata(&path).is_ok_and(|file| file.is_file()) {
        return Ok(path);
    }

    let url = format!(
        "{REPOSITORY}/releases/download/v{VERSION}/{SERVER}-{architecture}-{platform}.{archive}"
    );
    zed::set_language_server_installation_status(id, &Status::Downloading);
    let download = zed::download_file(&url, &directory, file_type)
        .and_then(|()| zed::make_file_executable(&path));
    if let Err(error) = download {
        let message = format!("failed to download {url}: {error}");
        zed::set_language_server_installation_status(id, &Status::Failed(message.clone()));
        return Err(message);
    }
    zed::set_language_server_installation_status(id, &Status::None);
    remove_other_versions(&directory);
    Ok(path)
}

/// Best effort: a version left behind only takes up space.
fn remove_other_versions(current: &str) {
    for entry in fs::read_dir(".").into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(SERVER) && name != current {
            fs::remove_dir_all(entry.path()).ok();
        }
    }
}

zed::register_extension!(AbnfExtension);
