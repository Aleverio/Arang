//! Terminal lifecycle and the event loop.

use std::io::{self, Stdout};
use std::time::Duration;

use arang_lua::Host;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::{input, render};

pub fn run(mut host: Host) -> anyhow::Result<i32> {
    install_panic_hook();
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = event_loop(&mut terminal, &mut host);

    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableBracketedPaste
    );
    let _ = terminal.show_cursor();

    result?;
    host.emit("quit", Vec::new())?;
    Ok(host.exit_code())
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    host: &mut Host,
) -> anyhow::Result<()> {
    let mut dirty = true;
    let mut last_revision = u64::MAX;

    loop {
        if host.should_quit() {
            break;
        }

        let revision = host.revision();
        if dirty || revision != last_revision {
            let host_ref = &mut *host;
            terminal.draw(|frame| {
                let area = frame.area();
                let view = host_ref.prepare_view(area.width, area.height);
                render::draw(frame, &view);
            })?;
            last_revision = host.revision();
            dirty = false;
        }

        if event::poll(Duration::from_millis(100))? {
            let event = event::read()?;
            dirty = true;
            match event {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    if let Some(name) = input::key_to_string(&key) {
                        host.handle_key(&name)?;
                    }
                }
                Event::Paste(text) => host.handle_paste(&text)?,
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }

    Ok(())
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableBracketedPaste);
        previous(info);
    }));
}
