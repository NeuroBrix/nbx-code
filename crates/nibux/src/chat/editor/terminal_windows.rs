//! Windows: the console's input out of line mode and echo while a line is typed, its keys given as the same
//! escape sequences a Unix terminal sends (virtual-terminal input), so one key reader serves both; its output reads
//! those sequences too (virtual-terminal processing). Processed input stays on: Ctrl-C still reaches the handler.
use std::sync::Mutex;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, SetConsoleMode, CONSOLE_MODE, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};

/// The modes found (input, output) before the editor changed them, while it has them changed.
static SAVED: Mutex<Option<(CONSOLE_MODE, CONSOLE_MODE)>> = Mutex::new(None);

/// While it lives, standard input gives each key as it is typed, unechoed.
pub(crate) struct Raw;

fn mode(handle: HANDLE) -> std::io::Result<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: a handle GetStdHandle gave, and a valid pointer to a u32
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(mode)
}

fn set(handle: HANDLE, mode: CONSOLE_MODE) -> std::io::Result<()> {
    // SAFETY: a handle GetStdHandle gave
    if unsafe { SetConsoleMode(handle, mode) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn handles() -> (HANDLE, HANDLE) {
    // SAFETY: no argument but a constant; the process's own standard handles
    unsafe { (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE)) }
}

impl Raw {
    pub(crate) fn enter() -> std::io::Result<Raw> {
        let (input, output) = handles();
        let found = (mode(input)?, mode(output)?);
        if let Ok(mut saved) = SAVED.lock() {
            *saved = Some(found);
        }
        let raw_in = (found.0 & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT)) | ENABLE_VIRTUAL_TERMINAL_INPUT;
        if let Err(e) = set(input, raw_in).and_then(|()| set(output, found.1 | ENABLE_VIRTUAL_TERMINAL_PROCESSING)) {
            restore();
            return Err(e);
        }
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        restore();
    }
}

/// The console as it was before the editor, when the editor has it changed; nothing otherwise.
pub(crate) fn restore() {
    let saved = SAVED.lock().ok().and_then(|mut saved| saved.take());
    if let Some((input_mode, output_mode)) = saved {
        let (input, output) = handles();
        let _ = set(input, input_mode);
        let _ = set(output, output_mode);
    }
}
