use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match (args.next().as_deref(), args.next()) {
        (Some("--version" | "-V"), None) => {
            println!("eiksy-cli {}", env!("EIKSY_VERSION"));
            return ExitCode::SUCCESS;
        }
        (Some("--help" | "-h"), None) => {
            println!("Eiksy — Think. Connect. Operate.\n\nUSAGE: eiksy-cli [--sessions | --help | --version]\nWithout arguments: local-host AI agent. --sessions: SSH/SFTP TUI.");
            return ExitCode::SUCCESS;
        }
        (Some("--sessions"), None) => eiksy_tui::run(),
        (None, None) => eiksy_tui::run_local_agent(),
        _ => {
            eprintln!("Invalid arguments. Try 'eiksy-cli --help'.");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("eiksy-cli: {error}");
            ExitCode::FAILURE
        }
    }
}
