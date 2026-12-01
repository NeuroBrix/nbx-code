//! The terminal under the editor: its standard input put out of line mode while a line is typed (no echo, each key
//! as it comes), and put back after, or by `restore` from the quitting Ctrl-C (an exit runs no drop). Signals stay
//! on: Ctrl-C still reaches the chat's handler (design page §21), Ctrl-Z still suspends.
use std::sync::Mutex;

/// The settings found before the editor changed them, while it has them changed.
static SAVED: Mutex<Option<libc::termios>> = Mutex::new(None);

/// While it lives, standard input gives each key as it is typed, unechoed.
pub(crate) struct Raw;

impl Raw {
    pub(crate) fn enter() -> std::io::Result<Raw> {
        // SAFETY: termios is plain data, filled by tcgetattr before it is read
        let mut settings: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: fd 0 and a valid pointer to the struct above
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut settings) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let found = settings;
        settings.c_lflag &= !(libc::ICANON | libc::ECHO | libc::IEXTEN);
        settings.c_cc[libc::VMIN] = 1;
        settings.c_cc[libc::VTIME] = 0;
        if let Ok(mut saved) = SAVED.lock() {
            *saved = Some(found);
        }
        // SAFETY: fd 0 and a valid termios
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, &settings) } != 0 {
            restore();
            return Err(std::io::Error::last_os_error());
        }
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        restore();
    }
}

/// The terminal as it was before the editor, when the editor has it changed; nothing otherwise.
pub(crate) fn restore() {
    let saved = SAVED.lock().ok().and_then(|mut saved| saved.take());
    if let Some(settings) = saved {
        // SAFETY: fd 0 and the termios tcgetattr gave
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, &settings) };
    }
}
