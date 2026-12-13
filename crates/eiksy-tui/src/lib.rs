//! Terminal presentation adapter. Business rules and security decisions belong
//! in core/application services, never in TUI event handlers.

use std::{error::Error, io};

use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    widgets::{Block, Borders, Paragraph},
    Terminal,
};

struct TerminalSession;

impl TerminalSession {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        if let Err(error) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

/// Start the first Rust TUI shell. This presentation-only slice does not yet
/// implement connection, credential, policy or command-execution behavior.
pub fn run() -> Result<(), Box<dyn Error>> {
    let _session = TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;

    loop {
        terminal.draw(|frame| {
            let view = Paragraph::new(vec![
                ratatui::text::Line::from("Rust runtime foundation"),
                ratatui::text::Line::from(""),
                ratatui::text::Line::from("The console will be the primary product surface."),
                ratatui::text::Line::from("Desktop (Tauri) will use the same application services."),
                ratatui::text::Line::from(""),
                ratatui::text::Line::from("SSH, SFTP, AI and secure storage are being migrated incrementally."),
                ratatui::text::Line::from(""),
                ratatui::text::Line::from("Press q or Esc to quit."),
            ])
            .block(Block::default().title(" Eiksy ").borders(Borders::ALL));
            frame.render_widget(view, frame.area());
        })?;

        if let Event::Key(key) = event::read()? {
            if key.kind == KeyEventKind::Press
                && matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
            {
                break;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn tui_is_its_own_presentation_crate() {
        assert_eq!(env!("CARGO_PKG_NAME"), "eiksy-tui");
    }
}
