//! Splits a shell script into its commands, the way a shell does.

/// One command of a script.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Command {
    /// The words without their quotes. `$()` stands for the output of another command.
    pub words: Vec<String>,
    /// Whether its output goes into a file.
    pub writes: bool,
    /// The here-document or here-string that it reads.
    pub input: Option<String>,
    /// Which command of the script it reads from, if it stands behind a `|`.
    pub reads_from: Option<usize>,
}

/// The longest calculation in `(( ))` that is looked for, in bytes.
const LONGEST_CALCULATION: usize = 300;

/// All commands of a script, also those inside `( )`, `$( )` and backticks.
pub fn commands(text: &str) -> Vec<Command> {
    let mut parser = Parser::new(text, text.len());
    if let Err(Unclosed(at)) = parser.run() {
        parser = Parser::new(text, at);
        // Quotes are plain characters now, so nothing can be left open.
        _ = parser.run();
    }
    parser.commands
}

/// Where a quote or a backtick starts that never ends.
struct Unclosed(usize);

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// From here on, quotes and backticks are plain characters.
    plain_from: usize,
    commands: Vec<Command>,
    /// The part of the script that is read now.
    scope: Scope,
    /// The parts around it.
    outer: Vec<Scope>,
    /// Here-documents whose text starts on the next line.
    documents: Vec<Document>,
}

struct Scope {
    kind: Kind,
    opened_at: usize,
    /// The command that the next word belongs to.
    command: usize,
    word: Option<String>,
    redirect: Option<Redirect>,
    /// Where the double quote starts that is open.
    quote: Option<usize>,
    /// Open parentheses that are part of a word.
    parentheses: usize,
    /// Open `${`.
    braces: usize,
    /// Whether the pattern of a `case` stands here.
    pattern: bool,
    /// Whether this is inside `[[ ]]`.
    compares: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Script,
    Parentheses,
    Backticks,
    /// The list in `a=(x y)`, or a calculation. It holds no commands of its own.
    Values,
}

enum Redirect {
    File,
    Ignored,
    HereString,
    HereDocument { indented: bool },
}

struct Document {
    command: usize,
    end: String,
    indented: bool,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, plain_from: usize) -> Self {
        Self {
            text,
            at: 0,
            plain_from,
            commands: vec![Command::default()],
            scope: Scope::new(Kind::Script, 0, 0),
            outer: Vec::new(),
            documents: Vec::new(),
        }
    }

    fn run(&mut self) -> Result<(), Unclosed> {
        while let Some(c) = self.text[self.at..].chars().next() {
            let start = self.at;
            self.at += c.len_utf8();
            if self.scope.quote.is_some() {
                self.quoted(c);
            } else if start < self.plain_from && matches!(c, '\'' | '"' | '`') {
                self.quote(c, start)?;
            } else if self.scope.braces > 0 {
                self.expansion(c);
            } else if self.scope.compares {
                self.comparison(c);
            } else {
                self.plain(c);
            }
        }
        self.end_word();
        self.first_open().map_or(Ok(()), |at| Err(Unclosed(at)))
    }

    /// Where the first quote or backtick starts that has not ended yet.
    fn first_open(&self) -> Option<usize> {
        let mut scopes = self.outer.iter().chain([&self.scope]);
        scopes.find_map(|scope| match scope.kind {
            Kind::Backticks => Some(scope.opened_at),
            _ => scope.quote,
        })
    }

    /// One character inside double quotes.
    fn quoted(&mut self, c: char) {
        match c {
            '"' => self.scope.quote = None,
            '\\' => match self.next() {
                Some('\n') => {}
                Some(c @ ('"' | '\\' | '$' | '`')) => self.push(c),
                Some(c) => {
                    self.push('\\');
                    self.push(c);
                }
                None => {}
            },
            '$' if self.rest().starts_with('(') => self.substitute(),
            '`' => self.backtick(self.at - 1),
            c => self.push(c),
        }
    }

    fn quote(&mut self, c: char, start: usize) -> Result<(), Unclosed> {
        match c {
            '\'' => {
                let Some(end) = self.rest().find('\'') else {
                    return Err(Unclosed(self.first_open().unwrap_or(start)));
                };
                let text = &self.text[self.at..self.at + end];
                self.word().push_str(text);
                self.at += end + 1;
            }
            '"' => {
                self.word();
                self.scope.quote = Some(start);
            }
            _ => self.backtick(start),
        }
        Ok(())
    }

    fn backtick(&mut self, start: usize) {
        if self.scope.kind == Kind::Backticks {
            self.close();
        } else {
            self.word().push_str("$()");
            self.open(Kind::Backticks, start);
        }
    }

    /// One character inside `${ }`.
    fn expansion(&mut self, c: char) {
        match c {
            '\\' => _ = self.next().map(|c| self.push(c)),
            '$' => self.dollar(),
            c => {
                self.scope.braces -= usize::from(c == '}');
                self.push(c);
            }
        }
    }

    /// One character inside `[[ ]]`. Only the word `]]` ends it, and nothing in it is a command.
    fn comparison(&mut self, c: char) {
        match c {
            '\\' => _ = self.next().map(|c| self.push(c)),
            '$' => self.dollar(),
            c if c.is_ascii_whitespace() || "()<>&|;".contains(c) => {
                self.end_word();
                if !self.scope.compares {
                    self.plain(c);
                }
            }
            c => self.push(c),
        }
    }

    /// One character outside of quotes.
    fn plain(&mut self, c: char) {
        let kind = self.scope.kind;
        match c {
            '\\' => self.escape(),
            '$' => self.dollar(),
            '(' => self.parenthesis(),
            ')' => self.closing_parenthesis(),
            _ if kind == Kind::Values => {}
            ' ' | '\t' => self.end_word(),
            '\r' if matches!(self.rest().chars().next(), None | Some('\n')) => self.end_word(),
            '#' if self.scope.word.is_none() => {
                self.at += self.rest().find('\n').unwrap_or(self.rest().len());
            }
            '\n' => {
                self.end_command(None);
                self.read_documents();
            }
            '|' if self.scope.pattern => self.end_word(),
            ';' => {
                let ends_case = self.skip(";") | self.skip("&");
                self.end_command(None);
                self.scope.pattern |= ends_case;
            }
            '&' if self.rest().starts_with('>') => {
                self.end_word();
                self.at += 1;
                self.skip(">");
                self.scope.redirect = Some(Redirect::File);
            }
            '&' => {
                self.skip("&");
                self.end_command(None);
            }
            '|' if self.skip("|") => self.end_command(None),
            '|' => {
                self.skip("&");
                self.end_word();
                let from = self.scope.command;
                self.end_command(Some(from));
            }
            '<' => self.input(),
            '>' => self.output(),
            c => self.push(c),
        }
    }

    fn escape(&mut self) {
        if self.skip("\r\n") {
            return;
        }
        match self.next() {
            Some('\n') | None => {}
            Some(c) => self.push(c),
        }
    }

    fn dollar(&mut self) {
        let rest = self.rest();
        if rest.starts_with('(') {
            self.substitute();
        } else if rest.starts_with('{') {
            self.word().push_str("${");
            self.at += 1;
            self.scope.braces += 1;
        } else if rest.starts_with('\'') && self.at < self.plain_from {
            self.escaped_string();
        } else {
            self.push('$');
        }
    }

    /// Reads `$'...'`, where a backslash means what it means in C.
    fn escaped_string(&mut self) {
        let body = self.at + 1;
        let mut text = String::new();
        let mut chars = self.text[body..].char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\'' => {
                    self.at = body + i + 1;
                    self.word().push_str(&text);
                    return;
                }
                '\\' => match chars.next() {
                    Some((_, 'n')) => text.push('\n'),
                    Some((_, 't')) => text.push('\t'),
                    Some((_, c)) => text.push(c),
                    None => {}
                },
                c => text.push(c),
            }
        }
        // The string never ends, so the quote after `$` is read as the start of a plain one.
        self.push('$');
    }

    /// Enters `$( )` or `$(( ))`, whose first parenthesis comes next.
    fn substitute(&mut self) {
        self.word().push_str("$()");
        self.at += 1;
        if self.calculates() {
            self.calculate();
        } else {
            self.open(Kind::Parentheses, self.at);
        }
    }

    /// Enters `(( ))`, whose second parenthesis comes next.
    fn calculate(&mut self) {
        self.at += 1;
        self.open(Kind::Values, self.at);
        self.scope.parentheses = 1;
    }

    /// Whether the parenthesis just read starts a calculation. If the two at the end are apart, as
    /// in `((a); b)`, these are commands.
    fn calculates(&self) -> bool {
        let Some(inside) = self.rest().strip_prefix('(') else {
            return false;
        };
        let mut open = 1;
        let mut bytes = inside.bytes().take(LONGEST_CALCULATION);
        while let Some(byte) = bytes.next() {
            match byte {
                b'(' => open += 1,
                b')' => open -= 1,
                _ => {}
            }
            if open == 0 {
                return bytes.next() == Some(b')');
            }
        }
        false
    }

    fn parenthesis(&mut self) {
        if self.scope.kind == Kind::Values || self.scope.pattern {
            self.scope.parentheses += usize::from(!self.scope.pattern);
            return;
        }
        let empty = self.rest().trim_start_matches([' ', '\t']).starts_with(')');
        let words = &self.commands[self.scope.command].words;
        let starts_command = can_start_command(words);
        match &self.scope.word {
            Some(word) if word.ends_with('=') => self.open(Kind::Values, self.at),
            _ if self.calculates() => {
                self.end_word();
                self.calculate();
            }
            Some(_) if empty && (starts_command || words == &["function"]) => {
                self.define_function();
            }
            None if empty && !starts_command => self.define_function(),
            None if starts_command => self.open(Kind::Parentheses, self.at),
            _ => {
                self.scope.parentheses += 1;
                self.push('(');
            }
        }
    }

    fn closing_parenthesis(&mut self) {
        let scope = &mut self.scope;
        if scope.pattern {
            scope.pattern = false;
            scope.word = None;
            let command = scope.command;
            self.commands[command].words.clear();
        } else if scope.parentheses > 0 {
            scope.parentheses -= 1;
            if scope.kind != Kind::Values {
                self.push(')');
            }
        } else if matches!(scope.kind, Kind::Parentheses | Kind::Values) {
            self.close();
        } else {
            self.end_command(None);
        }
    }

    /// Turns `name ( )` into `function name`.
    fn define_function(&mut self) {
        self.at += self.rest().find(')').map_or(0, |end| end + 1);
        let words = &mut self.commands[self.scope.command].words;
        let name = self.scope.word.take().or_else(|| words.pop());
        *words = std::iter::once("function".to_owned()).chain(name).collect();
        self.end_command(None);
    }

    fn input(&mut self) {
        self.drop_descriptor();
        let redirect = if self.rest().starts_with('(') {
            return self.substitute();
        } else if self.skip("<<") {
            Redirect::HereString
        } else if self.skip("<") {
            Redirect::HereDocument {
                indented: self.skip("-"),
            }
        } else {
            _ = self.skip("&") || self.skip(">");
            Redirect::Ignored
        };
        self.scope.redirect = Some(redirect);
    }

    fn output(&mut self) {
        let descriptor = self.drop_descriptor();
        if self.rest().starts_with('(') {
            return self.substitute();
        }
        let to_descriptor = !self.skip(">") && !self.skip("|") && self.skip("&");
        let copies = to_descriptor
            && self
                .rest()
                .starts_with(|c: char| c.is_ascii_digit() || c == '-');
        let writes = !copies && descriptor.is_none_or(|d| d == "1");
        self.scope.redirect = Some(if writes {
            Redirect::File
        } else {
            Redirect::Ignored
        });
    }

    /// The number right before `<` or `>`, which is not a word of the command.
    fn drop_descriptor(&mut self) -> Option<String> {
        let word = self.scope.word.take();
        if word
            .as_ref()
            .is_some_and(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
        {
            return word;
        }
        self.scope.word = word;
        self.end_word();
        None
    }

    /// Reads the text of every here-document that was announced on the line that just ended.
    fn read_documents(&mut self) {
        for document in std::mem::take(&mut self.documents) {
            let start = self.at;
            let mut end = self.text.len();
            self.at = self.text.len();
            let mut from = start;
            for line in self.text[start..].split_inclusive('\n') {
                let text = line.trim_end_matches('\n').trim_end_matches('\r');
                let text = if document.indented {
                    text.trim_start_matches('\t')
                } else {
                    text
                };
                if text == document.end {
                    end = from;
                    self.at = from + line.len();
                    break;
                }
                from += line.len();
            }
            self.commands[document.command].input = Some(self.text[start..end].to_owned());
        }
    }

    fn end_word(&mut self) {
        let scope = &mut self.scope;
        let Some(word) = scope.word.take() else {
            return;
        };
        if scope.kind == Kind::Values {
            return;
        }
        let command = &mut self.commands[scope.command];
        match scope.redirect.take() {
            None => {
                let starts_command = can_start_command(&command.words);
                if starts_command && is_keyword(&word) {
                    return;
                }
                let starts_case =
                    word == "in" && command.words.first().is_some_and(|w| w == "case");
                let ends_case = word == "esac" && command.words.is_empty();
                let names_function = command.words == ["function"];
                scope.compares = word != "]]" && (scope.compares || starts_command && word == "[[");
                scope.pattern &= !ends_case;
                command.words.push(word);
                if starts_case || names_function {
                    self.end_command(None);
                    self.scope.pattern = starts_case;
                }
            }
            Some(Redirect::File) => command.writes |= !word.starts_with("/dev/"),
            Some(Redirect::HereString) => command.input = Some(word),
            Some(Redirect::HereDocument { indented }) => self.documents.push(Document {
                command: scope.command,
                end: word,
                indented,
            }),
            Some(Redirect::Ignored) => {}
        }
    }

    fn end_command(&mut self, piped_from: Option<usize>) {
        self.end_word();
        let next = self.commands.len();
        let scope = &mut self.scope;
        scope.redirect = None;
        scope.parentheses = 0;
        scope.compares = false;
        scope.command = next;
        self.commands.push(Command {
            reads_from: piped_from,
            ..Command::default()
        });
    }

    fn open(&mut self, kind: Kind, at: usize) {
        let inner = Scope::new(kind, self.commands.len(), at);
        self.outer.push(std::mem::replace(&mut self.scope, inner));
        self.commands.push(Command::default());
    }

    fn close(&mut self) {
        self.end_word();
        let Some(outer) = self.outer.pop() else {
            return;
        };
        let inside = &self.text[self.scope.opened_at..self.at - 1];
        self.scope = outer;
        if let (Some(word), Some(program)) = (&mut self.scope.word, looked_up(inside)) {
            if let Some(before) = word.strip_suffix("$()") {
                *word = format!("{before}{program}");
            }
        }
    }

    fn word(&mut self) -> &mut String {
        self.scope.word.get_or_insert_default()
    }

    fn push(&mut self, c: char) {
        self.word().push(c);
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn next(&mut self) -> Option<char> {
        let c = self.rest().chars().next()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn skip(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        self.at += if found { text.len() } else { 0 };
        found
    }
}

impl Scope {
    const fn new(kind: Kind, command: usize, opened_at: usize) -> Self {
        Self {
            kind,
            opened_at,
            command,
            word: None,
            redirect: None,
            quote: None,
            parentheses: 0,
            braces: 0,
            pattern: false,
            compares: false,
        }
    }
}

/// The program whose path `$(which NAME)` or `$(command -v NAME)` stands for.
fn looked_up(inside: &str) -> Option<&str> {
    let inside = inside.trim_start_matches('`').trim();
    let finds = ["which ", "command -v "];
    let name = finds.iter().find_map(|find| inside.strip_prefix(find))?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    name.chars().all(is_plain).then_some(name)
}

/// Words that stand before a command and are not part of it.
fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "!" | "{" | "coproc" | "do" | "elif" | "else" | "if" | "then" | "until" | "while"
    )
}

/// Whether the next word after these is still the start of a command.
fn can_start_command(words: &[String]) -> bool {
    words.last().is_none_or(|word| word == "time")
}
