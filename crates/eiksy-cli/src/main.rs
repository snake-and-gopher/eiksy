use std::process::ExitCode;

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
        "Eiksy — Think. Connect. Operate.\n\nUSAGE:\n    eiksy [OPTIONS]\n\nOPTIONS:\n    -h, --help       Print help\n    -V, --version    Print version\n\nWith no options, start the interactive terminal interface."
    );
}
