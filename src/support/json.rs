//! JSON reading and writing (RFC 8259).

const MAX_NESTING: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// A number, as it was written.
    Number(String),
    Text(String),
    List(Vec<Json>),
    /// Members in the order they were written.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn text(value: &str) -> Self {
        Json::Text(value.to_owned())
    }

    pub fn number(value: impl ToString) -> Self {
        Json::Number(value.to_string())
    }

    pub fn optional(value: Option<String>) -> Self {
        match value {
            Some(value) => Json::Text(value),
            None => Json::Null,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let Json::Object(members) = self else {
            return None;
        };
        for (name, value) in members {
            if name == key {
                return Some(value);
            }
        }
        None
    }

    pub fn members(&self) -> Option<&Vec<(String, Json)>> {
        match self {
            Json::Object(members) => Some(members),
            _ => None,
        }
    }

    /// Writes with two-space indentation and no final newline.
    pub fn to_pretty(&self) -> String {
        let mut output = String::new();
        self.write(&mut output, 0);
        output
    }

    fn write(&self, output: &mut String, depth: usize) {
        match self {
            Json::Null => output.push_str("null"),
            Json::Bool(true) => output.push_str("true"),
            Json::Bool(false) => output.push_str("false"),
            Json::Number(number) => output.push_str(number),
            Json::Text(text) => write_text(output, text),
            Json::List(items) if items.is_empty() => output.push_str("[]"),
            Json::List(items) => {
                output.push('[');
                let mut first = true;
                for item in items {
                    separate(output, &mut first, depth + 1);
                    item.write(output, depth + 1);
                }
                new_line(output, depth);
                output.push(']');
            }
            Json::Object(members) if members.is_empty() => output.push_str("{}"),
            Json::Object(members) => {
                output.push('{');
                let mut first = true;
                for (name, value) in members {
                    separate(output, &mut first, depth + 1);
                    write_text(output, name);
                    output.push_str(": ");
                    value.write(output, depth + 1);
                }
                new_line(output, depth);
                output.push('}');
            }
        }
    }
}

fn separate(output: &mut String, first: &mut bool, depth: usize) {
    if !*first {
        output.push(',');
    }
    *first = false;
    new_line(output, depth);
}

fn new_line(output: &mut String, depth: usize) {
    output.push('\n');
    for _ in 0..depth {
        output.push_str("  ");
    }
}

fn write_text(output: &mut String, text: &str) {
    output.push('"');
    for ch in text.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\x08' => output.push_str("\\b"),
            '\x0c' => output.push_str("\\f"),
            _ if (ch as u32) < 32 => output.push_str(&format!("\\u{:04x}", ch as u32)),
            _ => output.push(ch),
        }
    }
    output.push('"');
}

pub fn parse(input: &str) -> Result<Json, String> {
    let mut parser = Parser {
        chars: input.chars().collect(),
        at: 0,
    };
    let value = parser.value(0)?;
    parser.space();
    if parser.at != parser.chars.len() {
        return Err(parser.error("trailing characters"));
    }
    Ok(value)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

impl Parser {
    fn error(&self, message: &str) -> String {
        format!("{message} at character {}", self.at + 1)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, wanted: char) -> bool {
        if self.peek() == Some(wanted) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.at += 1;
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, String> {
        for ch in word.chars() {
            if !self.eat(ch) {
                return Err(self.error("invalid literal"));
            }
        }
        Ok(value)
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth >= MAX_NESTING {
            return Err(self.error("too deeply nested"));
        }
        self.space();
        match self.peek() {
            Some('n') => self.word("null", Json::Null),
            Some('t') => self.word("true", Json::Bool(true)),
            Some('f') => self.word("false", Json::Bool(false)),
            Some('"') => Ok(Json::Text(self.string()?)),
            Some('[') => self.list(depth),
            Some('{') => self.object(depth),
            Some('-' | '0'..='9') => self.numeral(),
            _ => Err(self.error("expected a value")),
        }
    }

    fn list(&mut self, depth: usize) -> Result<Json, String> {
        self.at += 1;
        let mut items = Vec::new();
        self.space();
        if self.eat(']') {
            return Ok(Json::List(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.space();
            if self.eat(']') {
                return Ok(Json::List(items));
            }
            if !self.eat(',') {
                return Err(self.error("expected `,` or `]`"));
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, String> {
        self.at += 1;
        let mut members: Vec<(String, Json)> = Vec::new();
        self.space();
        if self.eat('}') {
            return Ok(Json::Object(members));
        }
        loop {
            self.space();
            if self.peek() != Some('"') {
                return Err(self.error("expected a member name"));
            }
            let name = self.string()?;
            self.space();
            if !self.eat(':') {
                return Err(self.error("expected `:`"));
            }
            let value = self.value(depth + 1)?;
            members.push((name, value));
            self.space();
            if self.eat('}') {
                return Ok(Json::Object(last_of_each(members)));
            }
            if !self.eat(',') {
                return Err(self.error("expected `,` or `}`"));
            }
        }
    }

    fn numeral(&mut self) -> Result<Json, String> {
        let start = self.at;
        self.eat('-');
        if !self.eat('0') {
            self.digits()?;
        }
        if self.eat('.') {
            self.digits()?;
        }
        if self.eat('e') || self.eat('E') {
            if !self.eat('+') {
                self.eat('-');
            }
            self.digits()?;
        }
        let number: String = self.chars[start..self.at].iter().collect();
        if !number.parse::<f64>().is_ok_and(f64::is_finite) {
            return Err(self.error("number out of range"));
        }
        Ok(Json::Number(number))
    }

    fn digits(&mut self) -> Result<(), String> {
        let start = self.at;
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.at += 1;
        }
        if self.at == start {
            return Err(self.error("expected a digit"));
        }
        Ok(())
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut text = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            self.at += 1;
            match ch {
                '"' => return Ok(text),
                '\\' => text.push(self.escape()?),
                _ if (ch as u32) < 32 => return Err(self.error("control character in string")),
                _ => text.push(ch),
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        let ch = self.peek();
        self.at += 1;
        Ok(match ch {
            Some('"') => '"',
            Some('\\') => '\\',
            Some('/') => '/',
            Some('b') => '\x08',
            Some('f') => '\x0c',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                let mut code = self.unit()?;
                if (0xd800..0xdc00).contains(&code) {
                    if !self.eat('\\') || !self.eat('u') {
                        return Err(self.error("unpaired surrogate"));
                    }
                    let low = self.unit()?;
                    if !(0xdc00..0xe000).contains(&low) {
                        return Err(self.error("unpaired surrogate"));
                    }
                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                }
                char::from_u32(code).ok_or_else(|| self.error("unpaired surrogate"))?
            }
            _ => return Err(self.error("invalid escape")),
        })
    }

    fn unit(&mut self) -> Result<u32, String> {
        let mut code = 0;
        for _ in 0..4 {
            let Some(digit) = self.peek().and_then(|ch| ch.to_digit(16)) else {
                return Err(self.error("invalid unicode escape"));
            };
            self.at += 1;
            code = code * 16 + digit;
        }
        Ok(code)
    }
}

/// Keeps the last of the members that share a name.
fn last_of_each(members: Vec<(String, Json)>) -> Vec<(String, Json)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut kept = Vec::new();
    for (name, value) in members.into_iter().rev() {
        if seen.insert(name.clone()) {
            kept.push((name, value));
        }
    }
    kept.reverse();
    kept
}
