use std::{path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--version") | Some("-V") => {
            println!("eiksy {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("migrate") => run_migration_command(args.collect()),
        Some(argument) => {
            eprintln!("unknown argument: {argument}\nTry 'eiksy --help'.");
            ExitCode::FAILURE
        }
        None => match eiksy_tui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("eiksy: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

fn print_help() {
    println!(
        "Eiksy — Think. Connect. Operate.\n\nUSAGE:\n    eiksy [OPTIONS]\n    eiksy migrate inspect --from <LEGACY_DIR>\n\nOPTIONS:\n    -h, --help       Print help\n    -V, --version    Print version\n\nMIGRATION:\n    migrate inspect  Read-only preview of legacy sessions/settings JSON.\n                     Does not access or move credentials.\n\nWith no options, start the interactive terminal interface."
    );
}

fn run_migration_command(args: Vec<String>) -> ExitCode {
    if args.first().map(String::as_str) != Some("inspect") {
        eprintln!("expected 'eiksy migrate inspect --from <LEGACY_DIR>'");
        return ExitCode::FAILURE;
    }

    let mut source = None;
    let mut index = 1;
    while index < args.len() {
        if args[index] == "--from" && index + 1 < args.len() {
            source = Some(PathBuf::from(&args[index + 1]));
            index += 2;
        } else {
            eprintln!("unexpected migration argument: {}", args[index]);
            return ExitCode::FAILURE;
        }
    }

    let Some(source) = source else {
        eprintln!("missing --from <LEGACY_DIR>");
        return ExitCode::FAILURE;
    };

    match eiksy_core::migration::inspect_legacy_directory(&source) {
        Ok(preview) => {
            println!("Legacy workspace inspection");
            println!("Source: {}", preview.source_directory.display());
            println!("Session profiles: {}", preview.sessions.len());
            println!(
                "Theme: {}",
                if preview.settings.theme.is_empty() {
                    "(default)"
                } else {
                    &preview.settings.theme
                }
            );
            println!(
                "Default protocol: {}",
                if preview.settings.default_protocol.is_empty() {
                    "(default)"
                } else {
                    &preview.settings.default_protocol
                }
            );
            println!(
                "Port forwarding rules: {}",
                preview.settings.port_forward_rules.len()
            );
            println!("\nRead-only preview completed. No files were changed.");
            println!(
                "Credentials, AI state and secure storage are not part of this migration slice."
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("migration inspection failed: {error}");
            ExitCode::FAILURE
        }
    }
}
