use super::{CommandProposal, Result};
use std::sync::LazyLock;

// One catalogue for both clients. Unknown arguments never inherit a preset.
const POLICY: &str = include_str!("policy.tsv");
type Tool = (&'static str, &'static str, Option<&'static str>);
pub static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let mut tools = Vec::new();
    for line in POLICY.lines() {
        let mut fields = line.split('\t');
        let group = fields.next().unwrap();
        let mode = fields.next().unwrap();
        let command = fields.next().unwrap();
        let (name, args) = command.split_once(' ').unwrap_or((command, ""));
        if !tools.iter().any(|t: &Tool| t.1 == name) {
            tools.push((
                group,
                name,
                (mode != "ask" && !args.contains('{')).then_some(args),
            ));
        }
    }
    tools
});

fn matches_arg(pattern: &str, value: &str) -> bool {
    match pattern {
        "{unit}" => {
            value.len() <= 81
                && value
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.@-".contains(&c))
        }
        "{count}" => {
            !value.starts_with('0')
                && value.bytes().all(|c| c.is_ascii_digit())
                && (1..=2).contains(&value.len())
        }
        _ => pattern == value,
    }
}

fn rule(command: &CommandProposal) -> Option<&'static str> {
    let text = command.display();
    POLICY.lines().find_map(|line| {
        let (_, rest) = line.split_once('\t')?;
        let (mode, pattern) = rest.split_once('\t')?;
        (pattern.split(' ').count() == command.args.len() + 1
            && pattern
                .split(' ')
                .zip(text.split(' '))
                .all(|(p, v)| matches_arg(p, v)))
        .then_some(mode)
    })
}

pub fn safe(command: &CommandProposal) -> bool {
    matches!(rule(command), Some("review" | "diagnostic"))
}
pub fn is_diagnostic(command: &CommandProposal) -> bool {
    rule(command) == Some("diagnostic")
}

pub fn validate_remote(command: &CommandProposal) -> Result<()> {
    command.validate()?;
    if command.display().len() > 300 {
        return Err("command exceeds 300 characters".into());
    }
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

pub fn patterns(name: &str) -> Vec<&'static str> {
    POLICY
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once('\t')?;
            let (mode, cmd) = rest.split_once('\t')?;
            (mode != "ask" && cmd.split(' ').next() == Some(name)).then_some(cmd)
        })
        .collect()
}

#[test]
fn shared_policy_examples() {
    for line in include_str!("cases.tsv").lines() {
        let (expected, cmd) = line.split_once('\t').unwrap();
        let mut words = cmd.split(' ');
        let op = CommandProposal {
            program: words.next().unwrap().into(),
            args: words.map(String::from).collect(),
        };
        let actual = if validate_remote(&op).is_err() {
            "deny"
        } else if is_diagnostic(&op) {
            "diagnostic"
        } else if safe(&op) {
            "review"
        } else {
            "ask"
        };
        assert_eq!(actual, expected, "{cmd}");
    }
    for line in POLICY.lines() {
        let mut fields = line.split('\t');
        fields.next();
        let mode = fields.next().unwrap();
        let example = fields
            .next()
            .unwrap()
            .replace("{unit}", "app.service")
            .replace("{count}", "10");
        let mut words = example.split(' ');
        let op = CommandProposal {
            program: words.next().unwrap().into(),
            args: words.map(String::from).collect(),
        };
        validate_remote(&op).unwrap();
        assert_eq!(rule(&op), Some(mode));
    }
}
