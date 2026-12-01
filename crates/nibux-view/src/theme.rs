//! The theme: colours as ROLES, in one place (design page §19). Code names a role, never a colour.

/// What a piece of text is, for the colour it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Accent,
    Agent,
    Tool,
    Dim,
    Code,
    Keyword,
    Str,
    Comment,
    Number,
    Added,
    Removed,
    Question,
    Error,
    /// Backgrounds: the person's request, a code block, an added line, a removed line.
    RequestBand,
    CodeBand,
    AddedBand,
    RemovedBand,
}

type Rgb = (u8, u8, u8);

const DARK: [(Role, Rgb); 17] = [
    (Role::Accent, (121, 192, 255)), (Role::Agent, (210, 168, 255)), (Role::Tool, (227, 179, 65)),
    (Role::Dim, (139, 148, 158)), (Role::Code, (255, 166, 87)), (Role::Keyword, (255, 123, 114)),
    (Role::Str, (165, 214, 255)), (Role::Comment, (110, 118, 129)), (Role::Number, (121, 192, 255)),
    (Role::Added, (126, 231, 135)), (Role::Removed, (255, 161, 152)), (Role::Question, (242, 204, 96)),
    (Role::Error, (248, 81, 73)), (Role::RequestBand, (33, 38, 45)), (Role::CodeBand, (22, 27, 34)),
    (Role::AddedBand, (18, 45, 30)), (Role::RemovedBand, (56, 22, 26)),
];

const LIGHT: [(Role, Rgb); 17] = [
    (Role::Accent, (9, 105, 218)), (Role::Agent, (130, 80, 223)), (Role::Tool, (154, 103, 0)),
    (Role::Dim, (101, 109, 118)), (Role::Code, (188, 76, 0)), (Role::Keyword, (207, 34, 46)),
    (Role::Str, (10, 48, 105)), (Role::Comment, (110, 119, 129)), (Role::Number, (5, 80, 174)),
    (Role::Added, (26, 127, 55)), (Role::Removed, (209, 36, 47)), (Role::Question, (154, 103, 0)),
    (Role::Error, (207, 34, 46)), (Role::RequestBand, (234, 238, 242)), (Role::CodeBand, (246, 248, 250)),
    (Role::AddedBand, (218, 251, 225)), (Role::RemovedBand, (255, 235, 233)),
];

/// How text is painted: a table of roles, or none (plain text: NO_COLOR, or an output that is not a terminal).
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    table: Option<&'static [(Role, Rgb); 17]>,
}

/// Emphasis beside the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Weight {
    pub bold: bool,
    pub italic: bool,
}

impl Theme {
    pub fn dark() -> Theme {
        Theme { table: Some(&DARK) }
    }
    pub fn light() -> Theme {
        Theme { table: Some(&LIGHT) }
    }
    pub fn plain() -> Theme {
        Theme { table: None }
    }
    /// By name (`dark`, `light`); `None` for any other name.
    pub fn named(name: &str) -> Option<Theme> {
        match name {
            "dark" => Some(Theme::dark()),
            "light" => Some(Theme::light()),
            _ => None,
        }
    }
    pub fn colour(self) -> bool {
        self.table.is_some()
    }

    fn rgb(self, role: Role) -> Option<Rgb> {
        self.table.and_then(|t| t.iter().find(|(r, _)| *r == role).map(|(_, c)| *c))
    }

    /// `text` in the role's colour (and weight); plain text when the theme has no colours.
    pub fn paint(self, role: Role, weight: Weight, text: &str) -> String {
        let Some((r, g, b)) = self.rgb(role) else { return text.to_string() };
        let mut codes = format!("38;2;{r};{g};{b}");
        if weight.bold {
            codes.push_str(";1");
        }
        if weight.italic {
            codes.push_str(";3");
        }
        format!("\x1b[{codes}m{text}\x1b[0m")
    }

    /// `line` (already painted) on the band's background, padded with spaces to `width` visible columns.
    pub fn band(self, band: Role, line: &str, width: usize) -> String {
        let pad = " ".repeat(width.saturating_sub(visible_width(line)));
        let Some((r, g, b)) = self.rgb(band) else { return format!("{line}{pad}") };
        let open = format!("\x1b[48;2;{r};{g};{b}m");
        // every reset inside the line would end the band: the band is opened again after each one
        format!("{open}{}{pad}\x1b[0m", line.replace("\x1b[0m", &format!("\x1b[0m{open}")))
    }
}

/// Columns a line takes on screen: its characters less the escape sequences.
pub fn visible_width(line: &str) -> usize {
    let mut width = 0;
    let mut in_escape = false;
    for c in line.chars() {
        match (in_escape, c) {
            (false, '\x1b') => in_escape = true,
            (true, 'm') => in_escape = false,
            (true, _) => {}
            (false, _) => width += 1,
        }
    }
    width
}
