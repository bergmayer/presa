//! Presa's unified application entry point.
use anyhow::Result;
use presa::app::launch::{Arguments, Mode};

fn main() -> Result<()> {
    #[cfg(target_os = "macos")]
    if std::env::args().nth(1).as_deref() == Some("--mtp-worker") {
        let location = std::env::args()
            .nth(2)
            .ok_or_else(|| anyhow::anyhow!("Missing USB location"))?
            .parse()?;
        std::process::exit(presa::services::player_sync::mtp::run_worker(location));
    }
    let arguments = Arguments::parse(std::env::args().skip(1), cfg!(feature = "desktop"))?;
    if arguments.help {
        println!(
            "Presa\n\nUsage: presa [--gui | --text | --terminal] [--no-audio] [--verbose]\n\n--gui       Native graphical window\n--text      Embedded terminal window\n--terminal  TUI in the invoking terminal\n\nDesktop builds restore the last successful windowed mode by default."
        );
        return Ok(());
    }
    if arguments.version {
        println!("Presa {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if arguments.mode == Mode::Terminal {
        return presa::terminal::run(&arguments);
    }
    #[cfg(feature = "desktop")]
    {
        presa::desktop::run_requested(arguments)
    }
    #[cfg(not(feature = "desktop"))]
    {
        Err(presa::app::launch::ArgumentError::DesktopUnavailable.into())
    }
}
