//! KiCad's s-expressions: lists of atoms and lists, atoms bare or quoted.

/// An atom or a list.
#[derive(Debug, Clone, PartialEq)]
pub enum Sexpr {
    Atom(String),
    List(Vec<Sexpr>),
}

impl Sexpr {
    /// A list's head: `segment` of `(segment (start …) …)`.
    pub fn head(&self) -> Option<&str> {
        match self {
            Sexpr::List(items) => items.first().and_then(Sexpr::atom),
            Sexpr::Atom(_) => None,
        }
    }

    pub fn atom(&self) -> Option<&str> {
        match self {
            Sexpr::Atom(text) => Some(text),
            Sexpr::List(_) => None,
        }
    }

    /// A list's items after its head.
    pub fn args(&self) -> &[Sexpr] {
        match self {
            Sexpr::List(items) if !items.is_empty() => &items[1..],
            _ => &[],
        }
    }

    /// The lists among its items headed `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Sexpr> + 'a {
        self.args()
            .iter()
            .filter(move |item| item.head() == Some(name))
    }

    /// The first list among its items headed `name`.
    pub fn get(&self, name: &str) -> Option<&Sexpr> {
        self.args().iter().find(|item| item.head() == Some(name))
    }

    /// Atom `k` after the head.
    pub fn text(&self, k: usize) -> Option<&str> {
        self.args().get(k).and_then(Sexpr::atom)
    }

    /// Atom `k` after the head, as a number.
    pub fn number(&self, k: usize) -> Option<f64> {
        self.text(k).and_then(|text| text.parse().ok())
    }

    /// The atoms after the head, as text.
    pub fn texts(&self) -> Vec<&str> {
        self.args().iter().filter_map(Sexpr::atom).collect()
    }

    /// Whether a bare atom `flag` is among its items: `locked`, `hide`.
    pub fn has(&self, flag: &str) -> bool {
        self.args().iter().any(|item| item.atom() == Some(flag))
    }
}

/// Parses one s-expression and what follows it, which must be blank.
pub fn parse(text: &str) -> Result<Sexpr, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
        line: 1,
    };
    parser.blank();
    let value = parser.value()?;
    parser.blank();
    if parser.at < parser.bytes.len() {
        return Err(parser.error("text after the board's last parenthesis"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    line: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> String {
        format!("line {}: {what}", self.line)
    }

    fn blank(&mut self) {
        while let Some(&byte) = self.bytes.get(self.at) {
            if byte == b'\n' {
                self.line += 1;
            }
            if !byte.is_ascii_whitespace() {
                break;
            }
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<Sexpr, String> {
        match self.bytes.get(self.at) {
            None => Err(self.error("the text ends inside a list")),
            Some(b'(') => {
                // Nested lists: a stack, so deep nesting cannot overflow.
                let mut stack: Vec<Vec<Sexpr>> = vec![Vec::new()];
                self.at += 1;
                loop {
                    let glued = self.at > 0 && self.bytes[self.at - 1] == b')';
                    self.blank();
                    let glued = glued && self.bytes.get(self.at - 1) == Some(&b')');
                    match self.bytes.get(self.at) {
                        None => return Err(self.error("the text ends inside a list")),
                        Some(b'(') => {
                            self.at += 1;
                            stack.push(Vec::new());
                        }
                        Some(b')') => {
                            self.at += 1;
                            let done = Sexpr::List(stack.pop().expect("open"));
                            match stack.last_mut() {
                                Some(outer) => outer.push(done),
                                None => return Ok(done),
                            }
                        }
                        Some(b'"') => {
                            let atom = self.atom()?;
                            stack.last_mut().expect("open").push(atom);
                        }
                        Some(_) => {
                            // An atom right after a ')' lost its '(', as
                            // `(a b)c 1)` in some of KiCad's own files: it
                            // opens a list, which that ')' closes.
                            if glued {
                                stack.push(Vec::new());
                            }
                            let atom = self.atom()?;
                            stack.last_mut().expect("open").push(atom);
                        }
                    }
                }
            }
            Some(b')') => Err(self.error("a ')' closes no list")),
            Some(_) => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<Sexpr, String> {
        if self.bytes[self.at] == b'"' {
            self.at += 1;
            let mut text = Vec::new();
            loop {
                match self.bytes.get(self.at) {
                    None => return Err(self.error("a quoted string runs to the end")),
                    Some(b'"') => {
                        self.at += 1;
                        break;
                    }
                    Some(b'\\') => {
                        let escaped = self.bytes.get(self.at + 1).copied();
                        text.push(match escaped {
                            Some(b'n') => b'\n',
                            Some(b't') => b'\t',
                            Some(other) => other,
                            None => return Err(self.error("a quoted string runs to the end")),
                        });
                        self.at += 2;
                    }
                    Some(&byte) => {
                        if byte == b'\n' {
                            self.line += 1;
                        }
                        text.push(byte);
                        self.at += 1;
                    }
                }
            }
            return String::from_utf8(text)
                .map(Sexpr::Atom)
                .map_err(|_| self.error("a quoted string is not UTF-8"));
        }
        let start = self.at;
        while let Some(&byte) = self.bytes.get(self.at) {
            if byte.is_ascii_whitespace() || byte == b'(' || byte == b')' {
                break;
            }
            self.at += 1;
        }
        Ok(Sexpr::Atom(
            String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_atoms_and_quoted_strings_parse() {
        let value = parse(
            "(kicad_pcb (version 20241229)\n  (net 1 \"/a b\\\"c\")\n  (x (curved_edges no)ratio 0.9) (y 1)) locked)",
        )
        .unwrap();
        assert_eq!(value.head(), Some("kicad_pcb"));
        assert_eq!(value.get("version").unwrap().number(0), Some(20241229.0));
        assert_eq!(value.get("net").unwrap().text(1), Some("/a b\"c"));
        assert_eq!(
            value.get("x").unwrap().get("ratio").unwrap().number(0),
            Some(0.9)
        );
        assert!(value.has("locked"));
        assert!(parse("(a (b)").unwrap_err().contains("ends inside"));
        assert!(parse("(a) (b)").is_err());
    }
}
