//! A model's licence, accepted by the person at the terminal before nibux fetches the model for them: the model, the
//! licence's name and its address are shown, and only `yes` typed accepts. Anything else refuses; without a terminal
//! there is nobody to ask, and that refuses too, by name (a script never accepts a licence for the person).
//!
//! What the hub names is shown escaped (`nibux_trust::safe`): no control character repaints the terminal, no invisible
//! one reorders the address the person reads. A licence the hub has no page for is said to have none.
//!
//! The acceptance is a value (`Accepted`): its caller sends it to the hub with the person's token, where it is recorded
//! for their account. This module sends nothing.
use nibux_trust::safe;
use std::io::{BufRead, Read, Write};

/// The most bytes of the answer read.
const MOST_ANSWER: u64 = 1024;

/// What the person accepted: the model (its hub slug), the licence (its id or name) and the address it was read at
/// (none when the hub has no page for it), as the hub gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub model: String,
    pub licence: String,
    pub url: Option<String>,
}

/// Asks the person to accept the licence `licence` of `model`, found at `url` (`None`: the hub has no page for it).
/// `terminal`: whether `input` and `output` are a person's terminal. The acceptance only when `yes` is typed (spaces
/// around it aside).
pub fn accept(model: &str, licence: &str, url: Option<&str>, terminal: bool, input: &mut dyn BufRead, output: &mut dyn Write)
              -> Result<Accepted, String> {
    let (shown_model, shown_licence) = (safe(model), safe(licence));
    let shown_url = url.map_or_else(|| "no licence page on the hub".to_string(), safe);
    if !terminal {
        return Err(format!("the licence of {shown_model} ({shown_licence}, {shown_url}) is accepted by typing yes at a \
                            terminal, and there is none here: run nibux at a terminal to accept it"));
    }
    let asked = format!("The model {shown_model} comes under the licence {shown_licence}: {shown_url}\nRead it, then type yes \
                         to accept it (anything else refuses): ");
    output.write_all(asked.as_bytes()).and_then(|()| output.flush()).map_err(|e| format!("the licence could not be asked: {e}"))?;
    let mut answer = String::new();
    input.take(MOST_ANSWER).read_line(&mut answer).map_err(|e| format!("the answer could not be read: {e}"))?;
    if answer.trim() == "yes" {
        Ok(Accepted { model: model.to_string(), licence: licence.to_string(), url: url.map(str::to_string) })
    } else {
        Err(format!("the licence {shown_licence} of {shown_model} was not accepted (yes was not typed): the model is not fetched"))
    }
}
