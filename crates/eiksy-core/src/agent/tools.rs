use super::{CommandProposal, Result};

// Only these remote programs are exposed to the model. Automatic grants cover
// one literal argv, never wildcard options (e.g. ip netns exec).
pub const TOOLS: &[(&str, &str, Option<&str>)] = &[
    ("System", "uptime", Some("")),
    ("System", "uname", Some("-a")),
    ("System", "id", Some("")),
    ("System", "hostname", Some("")),
    ("System", "free", Some("-h")),
    ("System", "df", Some("-h")),
    ("System", "lsblk", Some("")),
    ("System", "ps", None),
    ("System", "systemctl", None),
    ("System", "journalctl", None),
    ("Files", "pwd", Some("")),
    ("Files", "ls", Some("-la")),
    ("Files", "stat", None),
    ("Files", "du", None),
    ("Files", "cat", None),
    ("Files", "head", None),
    ("Files", "tail", None),
    ("Files", "grep", None),
    ("Files", "wc", None),
    ("Files", "sha256sum", None),
    ("Files", "mkdir", None),
    ("Files", "touch", None),
    ("Files", "cp", None),
    ("Files", "mv", None),
    ("Files", "rm", None),
    ("Files", "chmod", None),
    ("Files", "chown", None),
    ("Network", "ip", Some("addr show")),
    ("Network", "ss", Some("-lnt")),
    ("Network", "getent", None),
    ("Network", "resolvectl", Some("status")),
    ("Network", "ping", None),
    ("Network", "dig", None),
    ("Network", "traceroute", None),
    ("Network", "nmcli", Some("device status")),
];

pub fn validate_remote(command: &CommandProposal) -> Result<()> {
    command.validate()?;
    if !TOOLS.iter().any(|(_, name, _)| *name == command.program) {
        return Err("unsupported session utility".into());
    }
    if command.program == "ip"
        && command
            .args
            .iter()
            .any(|a| a == "exec" || a == "-batch" || a == "-b")
    {
        return Err("nested execution is not supported".into());
    }
    Ok(())
}

pub fn preset(name: &str) -> Option<CommandProposal> {
    let args = TOOLS.iter().find(|(_, n, _)| *n == name)?.2?;
    Some(CommandProposal {
        program: name.into(),
        args: args.split_whitespace().map(str::to_owned).collect(),
    })
}

// Never automatically submit file contents, directory listings or logs.
pub fn is_diagnostic(command: &CommandProposal) -> bool {
    matches!(
        command.program.as_str(),
        "uptime"
            | "uname"
            | "free"
            | "df"
            | "ip"
            | "ss"
            | "hostname"
            | "lsblk"
            | "resolvectl"
            | "nmcli"
    ) && preset(&command.program).as_ref() == Some(command)
}
