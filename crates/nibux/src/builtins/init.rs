//! `/init` (lot L14, design page §14): a draft `nibux.md` at the project's root, written by nibux from the answer of
//! ONE task the model runs with the read tools only (`Session::run_reading`). An existing `nibux.md` is never
//! overwritten: refused by name before the task, and again at the write (`create_new`).
use crate::args::Options;
use crate::session::Session;
use nibux_api::Cancel;
use nibux_loop::{Asker, LoopEvent, Outcome};
use std::io::Write;
use std::path::{Path, PathBuf};

/// What the model is asked.
const TASK: &str = "Write a draft nibux.md for this project: the file a coding agent reads at the start of every \
session. First look at the project with your tools (they only read): list its files, read its README and its build \
and test files. Then answer with the file's content only, in Markdown, under 60 lines: what the project is, how it \
is laid out, how to build it, how to run its tests (your best guess of the command, from what you saw: say it is a \
guess when it is one), and the conventions you noticed. Your answer is written to nibux.md as it is.";

fn file(project: &Path) -> PathBuf {
    project.join(nibux_memory::MEMORY_NAME)
}

/// `Ok` when the project has no nibux.md; its refusal by name otherwise.
pub(crate) fn absent(project: &Path) -> Result<(), String> {
    let file = file(project);
    match std::fs::symlink_metadata(&file) {
        Ok(_) => Err(format!("{} exists: /init never overwrites it (edit it, or remove it first)", file.display())),
        Err(_) => Ok(()),
    }
}

/// The task run, then its answer written as nibux.md; the outcome says what was written, or why nothing was.
pub(crate) fn run(session: &mut Session, options: &Options, cancel: Cancel, asker: &mut dyn Asker,
                  on_event: &mut dyn FnMut(&LoopEvent)) -> Outcome {
    if let Err(why) = absent(session.project()) {
        return Outcome::Failed(why);
    }
    match session.run_reading(TASK, "/init", options, cancel, asker, on_event) {
        Outcome::Done(answer) => written(&file(session.project()), &answer),
        other => other,
    }
}

/// The draft written, never over a file that appeared meanwhile.
fn written(file: &Path, answer: &str) -> Outcome {
    let text = format!("{}\n", unfenced(answer).trim_end());
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(file).and_then(|mut f| f.write_all(text.as_bytes()));
    match made {
        Ok(()) => Outcome::Done(format!("{} written ({} lines): a draft, read it and change what is wrong", file.display(), text.lines().count())),
        Err(e) => Outcome::Failed(format!("{}: not written ({e}); /init never overwrites a file", file.display())),
    }
}

/// The answer without the one code fence a model may put around a whole file.
fn unfenced(answer: &str) -> &str {
    let trimmed = answer.trim();
    let Some(inside) = trimmed.strip_prefix("```").and_then(|rest| rest.strip_suffix("```")) else { return answer };
    inside.split_once('\n').map_or(inside, |(_, body)| body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_fenced_answer_is_unfenced_and_any_other_kept() {
        assert_eq!(unfenced("```markdown\n# P\nText.\n```"), "# P\nText.\n");
        assert_eq!(unfenced("# P\n```sh\nmake\n```\n"), "# P\n```sh\nmake\n```\n");
    }
}
