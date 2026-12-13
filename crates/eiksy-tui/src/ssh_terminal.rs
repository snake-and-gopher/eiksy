//! Crossterm adapter for the core SSH shell worker.
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    terminal::{disable_raw_mode, enable_raw_mode},
};
use eiksy_core::ssh_shell::{SshShellError, SshShellEvent, SshShellHandle, TerminalSize};
use std::{
    io::{self, Write},
    time::Duration,
};

struct RawTerminal;

impl RawTerminal {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// Attach the local terminal to an already authenticated core shell.
/// Local raw mode is restored on every return path.
pub fn run_ssh_terminal(shell: SshShellHandle) -> io::Result<()> {
    let _terminal = RawTerminal::enter()?;
    let mut stdout = io::stdout();
    let (columns, rows) = crossterm::terminal::size()?;
    shell
        .resize(TerminalSize {
            columns: u32::from(columns),
            rows: u32::from(rows),
        })
        .map_err(map_shell_error)?;

    let mut finished = false;
    while !finished {
        if event::poll(Duration::from_millis(8))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if let Some(bytes) = encode_key(key) {
                        shell.send_input(&bytes).map_err(map_shell_error)?;
                    }
                }
                Event::Paste(text) => shell
                    .send_input(text.as_bytes())
                    .map_err(map_shell_error)?,
                Event::Resize(columns, rows) => shell
                    .resize(TerminalSize {
                        columns: u32::from(columns),
                        rows: u32::from(rows),
                    })
                    .map_err(map_shell_error)?,
                _ => {}
            }
        }

        loop {
            match shell.events().try_recv() {
                Ok(SshShellEvent::Started) => {}
                Ok(SshShellEvent::Output(bytes)) => {
                    stdout.write_all(&bytes)?;
                    stdout.flush()?;
                }
                Ok(SshShellEvent::Exited { .. }) => {
                    finished = true;
                    break;
                }
                Ok(SshShellEvent::Failed(error)) => return Err(map_shell_error(error)),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "SSH shell worker stopped unexpectedly",
                    ))
                }
            }
        }
    }

    shell.close().map_err(map_shell_error)
}

fn map_shell_error(error: SshShellError) -> io::Error {
    io::Error::other(format!("SSH terminal: {error:?}"))
}

fn encode_key(key: KeyEvent) -> Option<Vec<u8>> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        if let KeyCode::Char(character) = key.code {
            let character = character.to_ascii_lowercase();
            if character.is_ascii_alphabetic() {
                return Some(vec![character as u8 - b'a' + 1]);
            }
            if character == ' ' {
                return Some(vec![0]);
            }
        }
    }

    let bytes: &[u8] = match key.code {
        KeyCode::Enter => b"\r",
        KeyCode::Backspace => b"\x7f",
        KeyCode::Tab => b"\t",
        KeyCode::BackTab => b"\x1b[Z",
        KeyCode::Esc => b"\x1b",
        KeyCode::Up => b"\x1b[A",
        KeyCode::Down => b"\x1b[B",
        KeyCode::Right => b"\x1b[C",
        KeyCode::Left => b"\x1b[D",
        KeyCode::Home => b"\x1b[H",
        KeyCode::End => b"\x1b[F",
        KeyCode::PageUp => b"\x1b[5~",
        KeyCode::PageDown => b"\x1b[6~",
        KeyCode::Delete => b"\x1b[3~",
        KeyCode::Insert => b"\x1b[2~",
        KeyCode::F(1) => b"\x1bOP",
        KeyCode::F(2) => b"\x1bOQ",
        KeyCode::F(3) => b"\x1bOR",
        KeyCode::F(4) => b"\x1bOS",
        KeyCode::F(5) => b"\x1b[15~",
        KeyCode::F(6) => b"\x1b[17~",
        KeyCode::F(7) => b"\x1b[18~",
        KeyCode::F(8) => b"\x1b[19~",
        KeyCode::F(9) => b"\x1b[20~",
        KeyCode::F(10) => b"\x1b[21~",
        KeyCode::F(11) => b"\x1b[23~",
        KeyCode::F(12) => b"\x1b[24~",
        KeyCode::Char(character) => return Some(character.to_string().into_bytes()),
        _ => return None,
    };
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn maps_control_and_navigation_keys() {
        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            encode_key(key(KeyCode::Up, KeyModifiers::NONE)),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(vec![3])
        );
    }

    #[test]
    fn ignores_unmapped_keys() {
        assert_eq!(encode_key(key(KeyCode::F(20), KeyModifiers::NONE)), None);
    }
}
