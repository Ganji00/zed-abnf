use std::error::Error;

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    if std::env::args().any(|arg| arg == "--version") {
        println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let (connection, io_threads) = lsp_server::Connection::stdio();
    abnf_language_server::run(connection)?;
    io_threads.join()?;
    Ok(())
}
