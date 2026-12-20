//! Terminal conversation adapter. Never exposes a remote target in local-agent mode.
use eiksy_core::{
    agent::{configure_provider, Agent, ProviderConfig, Target},
    app::AppWorkspace,
    vault::SecureStorageState,
};
use std::{
    error::Error,
    io::{self, Write},
};
use zeroize::Zeroizing;

fn read_line(prompt: &str) -> io::Result<Option<String>> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end().to_owned()))
}
pub fn run_local_agent() -> Result<(), Box<dyn Error>> {
    let mut app = AppWorkspace::open()?;
    let mut agent = Agent::default();
    println!("Eiksy local-host agent. /provider /lock /new /audit /quit");
    println!("Model calls can propose local commands; all new commands require approval.");
    loop {
        let Some(line) = read_line("You > ")? else {
            return Ok(());
        };
        let result = match line.trim() {
            "/quit" | "/exit" => return Ok(()),
            "/new" => {
                if let Err(e) = agent.reset_history(&mut app, &Target::Local) {
                    eprintln!("{e}");
                }
                continue;
            }
            "/audit" => {
                for item in agent.snapshot().audit {
                    println!("{} {} {}", item.target, item.operation_hash, item.outcome);
                }
                continue;
            }
            "/lock" => {
                app.storage.lock();
                agent.clear();
                continue;
            }
            "/provider" => {
                if app.storage.state() != SecureStorageState::Unlocked {
                    super::profile_auth_ui::toggle_storage(&mut app.storage)?;
                }
                let Some(endpoint) = read_line("OpenAI-compatible base URL: ")? else {
                    return Ok(());
                };
                let Some(model) = read_line("Model: ")? else {
                    return Ok(());
                };
                let cloud =
                    read_line("Allow HTTPS remote provider? [y/N] ")?.is_some_and(|s| s == "y");
                let token = Zeroizing::new(
                    rpassword::prompt_password("Provider token (optional): ")?.into_bytes(),
                );
                agent.clear();
                configure_provider(
                    &mut app,
                    ProviderConfig {
                        endpoint,
                        model,
                        cloud,
                    },
                    token,
                )
                .map(|_| agent.snapshot())
            }
            "" => continue,
            _ => {
                if app.storage.state() != SecureStorageState::Unlocked {
                    if let Err(error) = super::profile_auth_ui::toggle_storage(&mut app.storage) {
                        eprintln!("{error}");
                        continue;
                    }
                }
                agent.ask(&mut app, Target::Local, line)
            }
        };
        match result {
            Ok(mut response) => {
                if let Some(last) = response.messages.last() {
                    if last.role == "assistant" {
                        println!("Eiksy > {}", safe_terminal(&last.text));
                    }
                }
                if let Some(pending) = response.pending.take() {
                    println!(
                        "Target: {}\nCommand: {}",
                        pending.target_label, pending.command
                    );
                    let answer = read_line("Allow once [y], always this chat [a], deny [N]: ")?;
                    let decision = match answer.as_deref() {
                        Some("y") => "allow",
                        Some("a") => "always",
                        _ => "deny",
                    };
                    match agent.decide(&mut app, &pending.id, decision) {
                        Ok(value) => response = value,
                        Err(error) => {
                            eprintln!("{error}");
                            continue;
                        }
                    }
                }
                if let Some(result) = response.last_result {
                    println!(
                        "Exit: {:?}{}\n{}\n{}",
                        result.status,
                        if result.truncated { " (truncated)" } else { "" },
                        safe_terminal(&result.stdout),
                        safe_terminal(&result.stderr)
                    );
                    println!("Output stays local. Submit only the sanitized facts you want the model to see.");
                }
            }
            Err(error) => eprintln!("{error}"),
        }
    }
}

fn safe_terminal(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}
