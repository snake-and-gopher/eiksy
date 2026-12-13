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
        "Eiksy — Think. Connect. Operate.\n\nUSAGE:\n    eiksy [OPTIONS]\n    eiksy migrate inspect --from <LEGACY_DIR>\n    eiksy migrate import --from <LEGACY_DIR> --to <RUST_DIR>\n\nOPTIONS:\n    -h, --help       Print help\n    -V, --version    Print version\n\nMIGRATION:\n    migrate inspect  Read-only preview of legacy sessions/settings JSON.\n                     Does not access or move credentials.\n    migrate import   Create a new versioned Rust workspace from legacy\n                     non-secret metadata. Never overwrites an existing store.\n\nWith no options, start the interactive terminal interface."
    );
}

fn run_migration_command(args: Vec<String>) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("inspect") => run_inspect_command(&args[1..]),
        Some("import") => run_import_command(&args[1..]),
        _ => {
            eprintln!("expected 'eiksy migrate inspect' or 'eiksy migrate import'");
            ExitCode::FAILURE
        }
    }
}

fn parse_directory_args(
    args: &[String],
    needs_destination: bool,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    let mut source = None;
    let mut destination = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--from" if index + 1 < args.len() => {
                source = Some(PathBuf::from(&args[index + 1]));
                index += 2;
            }
            "--to" if needs_destination && index + 1 < args.len() => {
                destination = Some(PathBuf::from(&args[index + 1]));
                index += 2;
            }
            other => {
                return Err(format!(
                    "unexpected or incomplete migration argument: {other}"
                ))
            }
        }
    }
    let source = source.ok_or_else(|| "missing --from <LEGACY_DIR>".to_string())?;
    if needs_destination && destination.is_none() {
        return Err("missing --to <RUST_DIR>".to_string());
    }
    Ok((source, destination))
}

fn run_inspect_command(args: &[String]) -> ExitCode {
    let (source, _) = match parse_directory_args(args, false) {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match eiksy_core::migration::inspect_legacy_directory(&source) {
        Ok(preview) => {
            println!("Legacy workspace inspection");
            println!("Source: {}", preview.source_directory.display());
            println!("Session profiles: {}", preview.sessions.len());
            println!("Theme: {}", preview.settings.theme);
            println!("Default protocol: {}", preview.settings.default_protocol);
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

fn run_import_command(args: &[String]) -> ExitCode {
    let (source, destination) = match parse_directory_args(args, true) {
        Ok((source, destination)) => (source, destination.expect("validated destination")),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let preview = match eiksy_core::migration::inspect_legacy_directory(&source) {
        Ok(preview) => preview,
        Err(error) => {
            eprintln!("legacy import validation failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let count = preview.sessions.len();
    match eiksy_core::persistence::WorkspaceStore::create(
        &destination,
        preview.sessions,
        preview.settings,
    ) {
        Ok(store) => {
            println!(
                "Imported {count} session profiles into {}",
                store.file_path().display()
            );
            println!("Non-secret settings were imported. Legacy files were not modified.");
            println!("Credentials, AI state and secure storage were not imported.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("workspace import failed: {error}");
            ExitCode::FAILURE
        }
    }
}
