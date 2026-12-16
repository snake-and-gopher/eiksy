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

/// Result of leaving an attached SSH terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshTerminalExit {
    RemoteClosed,
    LocalDisconnect,
}

/// Attach the local terminal to an already authenticated core shell.
/// Ctrl+Shift+Q disconnects locally without sending input to the remote shell.
/// Local raw mode is restored on every return path.
pub fn run_ssh_terminal(shell: SshShellHandle) -> io::Result<SshTerminalExit> {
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
    let mut local_disconnect = false;
    let mut remote_closed = false;
    while !finished {
        if event::poll(Duration::from_millis(8))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if is_disconnect_key(key) {
                        local_disconnect = true;
                        finished = true;
                        break;
                    }
                    if let Some(bytes) = encode_key(key) {
                        shell.send_input(&bytes).map_err(map_shell_error)?;
                    }
                }
                Event::Paste(text) => shell.send_input(text.as_bytes()).map_err(map_shell_error)?,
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
                Ok(SshShellEvent::OutputTruncated) => {
                    stdout.write_all(b"\r\n[SSH output truncated while detached or busy]\r\n")?;
                    stdout.flush()?;
                }
                Ok(SshShellEvent::Output(bytes)) => {
                    stdout.write_all(&bytes)?;
                    stdout.flush()?;
                }
                Ok(SshShellEvent::Exited { .. }) => {
                    remote_closed = true;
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

    shell.close().map_err(map_shell_error)?;
    Ok(if local_disconnect {
        SshTerminalExit::LocalDisconnect
    } else if remote_closed {
        SshTerminalExit::RemoteClosed
    } else {
        SshTerminalExit::RemoteClosed
    })
}

fn is_disconnect_key(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('q' | 'Q'))
        && key
            .modifiers
            .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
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
    fn local_disconnect_hotkey_is_not_forwarded_to_remote_shell() {
        assert!(is_disconnect_key(key(
            KeyCode::Char('q'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        )));
        assert!(is_disconnect_key(key(
            KeyCode::Char('Q'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        )));
        assert!(!is_disconnect_key(key(
            KeyCode::Char('q'),
            KeyModifiers::CONTROL
        )));
        assert!(!is_disconnect_key(key(
            KeyCode::Char('q'),
            KeyModifiers::NONE
        )));
    }

    #[test]
    fn ignores_unmapped_keys() {
        assert_eq!(encode_key(key(KeyCode::F(20), KeyModifiers::NONE)), None);
    }
}
