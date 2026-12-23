//! TOML 1.0 reading, and writing of flat documents.
//!
//! Floats and dates are checked only for shape and kept as text, since no
//! setting uses them.

use std::collections::BTreeMap;

const MAX_NESTING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Toml {
    Text(String),
    Integer(i64),
    Bool(bool),
    List(Vec<Toml>),
    Table(Table),
    /// A float, date or time, as it was written.
    Other(String),
}

/// How a table came to be, which decides what may still be added to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Origin {
    /// Named only as part of a longer header.
    Implicit,
    Header,
    Dotted,
    Inline,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub values: BTreeMap<String, Toml>,
    origin: Origin,
    /// Which lists came from `[[name]]`, so that more may follow.
    growing: Vec<String>,
}

impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl Table {
    fn new(origin: Origin) -> Self {
        Self {
            values: BTreeMap::new(),
            origin,
            growing: Vec::new(),
        }
    }

    pub fn text(&self, key: &str) -> Result<Option<String>, String> {
        match self.values.get(key) {
            None => Ok(None),
            Some(Toml::Text(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("`{key}` must be a string")),
        }
    }

    pub fn boolean(&self, key: &str) -> Result<Option<bool>, String> {
        match self.values.get(key) {
            None => Ok(None),
            Some(Toml::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(format!("`{key}` must be true or false")),
        }
    }

    pub fn unsigned(&self, key: &str) -> Result<Option<u64>, String> {
        match self.values.get(key) {
            None => Ok(None),
            Some(Toml::Integer(value)) if *value >= 0 => Ok(Some(*value as u64)),
            Some(_) => Err(format!("`{key}` must be a non-negative integer")),
        }
    }

    pub fn texts(&self, key: &str) -> Result<Vec<String>, String> {
        let wrong = || format!("`{key}` must be a list of strings");
        match self.values.get(key) {
            None => Ok(Vec::new()),
            Some(Toml::List(items)) => {
                let mut texts = Vec::new();
                for item in items {
                    match item {
                        Toml::Text(text) => texts.push(text.clone()),
                        _ => return Err(wrong()),
                    }
                }
                Ok(texts)
            }
            Some(_) => Err(wrong()),
        }
    }
}

/// Quotes text as a basic string.
pub fn quote(text: &str) -> String {
    let mut output = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            _ if (ch as u32) < 32 || ch == '\x7f' => {
                output.push_str(&format!("\\u{:04X}", ch as u32));
            }
            _ => output.push(ch),
        }
    }
    output.push('"');
    output
}

pub fn parse(input: &str) -> Result<Table, String> {
    let mut parser = Parser {
        chars: input.chars().collect(),
        at: 0,
    };
    parser.document()
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

impl Parser {
    fn error(&self, message: &str) -> String {
        let end = self.at.min(self.chars.len());
        let mut line = 1;
        for ch in &self.chars[..end] {
            if *ch == '\n' {
                line += 1;
            }
        }
        format!("TOML parse error at line {line}: {message}")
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

    fn eat_all(&mut self, wanted: &str) -> bool {
        let mut at = self.at;
        for ch in wanted.chars() {
            if self.chars.get(at).copied() != Some(ch) {
                return false;
            }
            at += 1;
        }
        self.at = at;
        true
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.at += 1;
        }
    }

    fn comment(&mut self) -> Result<(), String> {
        if self.eat('#') {
            while let Some(ch) = self.peek() {
                if ch == '\n' || (ch == '\r' && self.chars.get(self.at + 1) == Some(&'\n')) {
                    break;
                }
                if is_control(ch) {
                    return Err(self.error("control character in comment"));
                }
                self.at += 1;
            }
        }
        Ok(())
    }

    fn new_line(&mut self) -> bool {
        self.eat('\n') || self.eat_all("\r\n")
    }

    fn end_of_line(&mut self) -> Result<(), String> {
        self.space();
        self.comment()?;
        if self.peek().is_none() || self.new_line() {
            Ok(())
        } else {
            Err(self.error("expected the end of the line"))
        }
    }

    fn blank_lines(&mut self) -> Result<(), String> {
        loop {
            self.space();
            self.comment()?;
            if !self.new_line() {
                return Ok(());
            }
        }
    }

    fn document(&mut self) -> Result<Table, String> {
        let mut root = Table::new(Origin::Header);
        let mut path: Vec<String> = Vec::new();
        loop {
            self.blank_lines()?;
            if self.peek().is_none() {
                return Ok(root);
            }
            if self.eat('[') {
                let repeated = self.eat('[');
                path = self.key()?;
                if !self.eat(']') || (repeated && !self.eat(']')) {
                    return Err(self.error("unclosed table header"));
                }
                self.header(&mut root, &path, repeated)?;
            } else {
                let key = self.key()?;
                if !self.eat('=') {
                    return Err(self.error("expected `=`"));
                }
                self.space();
                let value = self.value(0)?;
                let Some(table) = descend(&mut root, &path) else {
                    return Err(self.error("invalid table"));
                };
                self.insert(table, &key, value)?;
            }
            self.end_of_line()?;
        }
    }

    fn header(&self, root: &mut Table, path: &[String], repeated: bool) -> Result<(), String> {
        let (last, parents) = match path.split_last() {
            Some(parts) => parts,
            None => return Err(self.error("empty table header")),
        };
        let mut table = root;
        for name in parents {
            if !table.values.contains_key(name) {
                table
                    .values
                    .insert(name.clone(), Toml::Table(Table::new(Origin::Implicit)));
            }
            let growing = table.growing.contains(name);
            table = match table.values.get_mut(name) {
                Some(Toml::Table(inner)) if inner.origin != Origin::Inline => inner,
                Some(Toml::List(items)) if growing => match items.last_mut() {
                    Some(Toml::Table(inner)) => inner,
                    _ => return Err(self.error("invalid table header")),
                },
                _ => return Err(self.error("a table header names a value")),
            };
        }
        if repeated {
            let growing = table.growing.contains(last);
            match table.values.get_mut(last) {
                None => {
                    let first = Toml::Table(Table::new(Origin::Header));
                    table.values.insert(last.clone(), Toml::List(vec![first]));
                    table.growing.push(last.clone());
                }
                Some(Toml::List(items)) if growing => {
                    items.push(Toml::Table(Table::new(Origin::Header)));
                }
                Some(_) => return Err(self.error("duplicate key")),
            }
            return Ok(());
        }
        match table.values.get_mut(last) {
            None => {
                let added = Toml::Table(Table::new(Origin::Header));
                table.values.insert(last.clone(), added);
                Ok(())
            }
            Some(Toml::Table(inner)) if inner.origin == Origin::Implicit => {
                inner.origin = Origin::Header;
                Ok(())
            }
            Some(_) => Err(self.error("duplicate table")),
        }
    }

    fn insert(&self, table: &mut Table, key: &[String], value: Toml) -> Result<(), String> {
        let (last, parents) = match key.split_last() {
            Some(parts) => parts,
            None => return Err(self.error("empty key")),
        };
        let mut table = table;
        for name in parents {
            if !table.values.contains_key(name) {
                table
                    .values
                    .insert(name.clone(), Toml::Table(Table::new(Origin::Dotted)));
            }
            table = match table.values.get_mut(name) {
                Some(Toml::Table(inner)) if inner.origin == Origin::Dotted => inner,
                _ => return Err(self.error("a dotted key extends a finished value")),
            };
        }
        if table.values.contains_key(last) {
            return Err(self.error("duplicate key"));
        }
        table.values.insert(last.clone(), value);
        Ok(())
    }

    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut parts = Vec::new();
        loop {
            self.space();
            let part = match self.peek() {
                Some('"') => {
                    self.at += 1;
                    self.basic(false)?
                }
                Some('\'') => {
                    self.at += 1;
                    self.literal(false)?
                }
                _ => {
                    let mut bare = String::new();
                    while let Some(ch) = self.peek() {
                        if !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                            break;
                        }
                        bare.push(ch);
                        self.at += 1;
                    }
                    if bare.is_empty() {
                        return Err(self.error("expected a key"));
                    }
                    bare
                }
            };
            parts.push(part);
            self.space();
            if parts.len() > MAX_NESTING {
                return Err(self.error("key is too deeply nested"));
            }
            if !self.eat('.') {
                return Ok(parts);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Toml, String> {
        if depth > MAX_NESTING {
            return Err(self.error("value is too deeply nested"));
        }
        match self.peek() {
            Some('"') => {
                if self.eat_all("\"\"\"") {
                    if !self.eat('\n') {
                        self.eat_all("\r\n");
                    }
                    return Ok(Toml::Text(self.basic(true)?));
                }
                self.at += 1;
                Ok(Toml::Text(self.basic(false)?))
            }
            Some('\'') => {
                if self.eat_all("'''") {
                    if !self.eat('\n') {
                        self.eat_all("\r\n");
                    }
                    return Ok(Toml::Text(self.literal(true)?));
                }
                self.at += 1;
                Ok(Toml::Text(self.literal(false)?))
            }
            Some('[') => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.blank_lines()?;
                    if self.eat(']') {
                        return Ok(Toml::List(items));
                    }
                    items.push(self.value(depth + 1)?);
                    self.blank_lines()?;
                    if self.eat(']') {
                        return Ok(Toml::List(items));
                    }
                    if !self.eat(',') {
                        return Err(self.error("expected `,` or `]`"));
                    }
                }
            }
            Some('{') => self.inline_table(depth),
            _ => self.scalar(),
        }
    }

    fn inline_table(&mut self, depth: usize) -> Result<Toml, String> {
        self.at += 1;
        let mut table = Table::new(Origin::Inline);
        self.space();
        if self.eat('}') {
            return Ok(Toml::Table(table));
        }
        loop {
            let key = self.key()?;
            if !self.eat('=') {
                return Err(self.error("expected `=`"));
            }
            self.space();
            let value = self.value(depth + 1)?;
            self.insert(&mut table, &key, value)?;
            self.space();
            if self.eat('}') {
                return Ok(Toml::Table(table));
            }
            if !self.eat(',') {
                return Err(self.error("expected `,` or `}`"));
            }
        }
    }

    fn scalar(&mut self) -> Result<Toml, String> {
        let mut word = String::new();
        while let Some(ch) = self.peek() {
            let part = ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.' | '_' | ':');
            // A date and its time may be apart by one space.
            let joined = ch == ' '
                && word.len() == 10
                && is_date(&word)
                && self
                    .chars
                    .get(self.at + 1)
                    .is_some_and(|next| next.is_ascii_digit());
            if !part && !joined {
                break;
            }
            word.push(ch);
            self.at += 1;
        }
        match word.as_str() {
            "true" => return Ok(Toml::Bool(true)),
            "false" => return Ok(Toml::Bool(false)),
            "inf" | "+inf" | "-inf" | "nan" | "+nan" | "-nan" => return Ok(Toml::Other(word)),
            _ => {}
        }
        if let Some(value) = integer(&word) {
            return Ok(Toml::Integer(value));
        }
        if is_float(&word) || is_moment(&word) {
            return Ok(Toml::Other(word));
        }
        Err(self.error("invalid value"))
    }

    fn literal(&mut self, multi_line: bool) -> Result<String, String> {
        let mut text = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            if ch == '\'' {
                if !multi_line {
                    self.at += 1;
                    return Ok(text);
                }
                if let Some(quotes) = self.closing('\'') {
                    for _ in 3..quotes {
                        text.push('\'');
                    }
                    return Ok(text);
                }
            }
            self.plain(ch, multi_line, &mut text)?;
        }
    }

    fn basic(&mut self, multi_line: bool) -> Result<String, String> {
        let mut text = String::new();
        loop {
            let Some(ch) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            if ch == '"' {
                if !multi_line {
                    self.at += 1;
                    return Ok(text);
                }
                if let Some(quotes) = self.closing('"') {
                    for _ in 3..quotes {
                        text.push('"');
                    }
                    return Ok(text);
                }
            }
            if ch == '\\' {
                self.at += 1;
                if multi_line && self.line_continues() {
                    while matches!(self.peek(), Some(' ' | '\t' | '\n'))
                        || (self.peek() == Some('\r') && self.chars.get(self.at + 1) == Some(&'\n'))
                    {
                        self.at += 1;
                    }
                    continue;
                }
                text.push(self.escape()?);
                continue;
            }
            self.plain(ch, multi_line, &mut text)?;
        }
    }

    /// Reads three to five quotes that end a multi-line string.
    fn closing(&mut self, quote: char) -> Option<usize> {
        let mut count = 0;
        while count < 5 && self.chars.get(self.at + count) == Some(&quote) {
            count += 1;
        }
        if count < 3 {
            return None;
        }
        self.at += count;
        Some(count)
    }

    fn line_continues(&self) -> bool {
        let mut at = self.at;
        while matches!(self.chars.get(at), Some(' ' | '\t')) {
            at += 1;
        }
        match self.chars.get(at) {
            Some('\n') => true,
            Some('\r') => self.chars.get(at + 1) == Some(&'\n'),
            _ => false,
        }
    }

    fn plain(&mut self, ch: char, multi_line: bool, text: &mut String) -> Result<(), String> {
        if multi_line && self.new_line() {
            text.push('\n');
            return Ok(());
        }
        if is_control(ch) {
            return Err(self.error("control character in string"));
        }
        text.push(ch);
        self.at += 1;
        Ok(())
    }

    fn escape(&mut self) -> Result<char, String> {
        let ch = self.peek();
        self.at += 1;
        let width = match ch {
            Some('b') => return Ok('\x08'),
            Some('t') => return Ok('\t'),
            Some('n') => return Ok('\n'),
            Some('f') => return Ok('\x0c'),
            Some('r') => return Ok('\r'),
            Some('"') => return Ok('"'),
            Some('\\') => return Ok('\\'),
            Some('u') => 4,
            Some('U') => 8,
            _ => return Err(self.error("invalid escape")),
        };
        let mut code: u32 = 0;
        for _ in 0..width {
            let Some(digit) = self.peek().and_then(|ch| ch.to_digit(16)) else {
                return Err(self.error("invalid unicode escape"));
            };
            self.at += 1;
            code = (code << 4) | digit;
        }
        char::from_u32(code).ok_or_else(|| self.error("invalid unicode escape"))
    }
}

/// Finds the table that the latest header opened.
fn descend<'a>(root: &'a mut Table, path: &[String]) -> Option<&'a mut Table> {
    let mut table = root;
    for name in path {
        table = match table.values.get_mut(name)? {
            Toml::Table(inner) => inner,
            Toml::List(items) => match items.last_mut()? {
                Toml::Table(inner) => inner,
                _ => return None,
            },
            _ => return None,
        };
    }
    Some(table)
}

fn is_control(ch: char) -> bool {
    ((ch as u32) < 32 && ch != '\t') || ch == '\x7f'
}

/// Digits with single underscores between them.
fn digits(text: &str, radix: u32) -> Option<String> {
    let mut kept = String::new();
    let mut after_digit = false;
    for ch in text.chars() {
        if ch == '_' && after_digit {
            after_digit = false;
        } else if ch.is_digit(radix) {
            kept.push(ch);
            after_digit = true;
        } else {
            return None;
        }
    }
    if after_digit {
        Some(kept)
    } else {
        None
    }
}

fn integer(word: &str) -> Option<i64> {
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = word.strip_prefix(prefix) {
            return i64::from_str_radix(&digits(rest, radix)?, radix).ok();
        }
    }
    let (sign, rest) = split_sign(word);
    let kept = digits(rest, 10)?;
    if kept.len() > 1 && kept.starts_with('0') {
        return None;
    }
    format!("{sign}{kept}").parse().ok()
}

fn split_sign(word: &str) -> (&str, &str) {
    if let Some(rest) = word.strip_prefix('-') {
        ("-", rest)
    } else if let Some(rest) = word.strip_prefix('+') {
        ("", rest)
    } else {
        ("", word)
    }
}

fn is_float(word: &str) -> bool {
    let (_, rest) = split_sign(word);
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (rest, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let whole_valid =
        digits(whole, 10).is_some_and(|kept| kept.len() == 1 || !kept.starts_with('0'));
    whole_valid
        && (fraction.is_some() || exponent.is_some())
        && fraction.is_none_or(|part| digits(part, 10).is_some())
        && exponent.is_none_or(|part| digits(split_sign(part).1, 10).is_some())
}

/// Checks text against a shape where `0` stands for any digit.
fn has_shape(text: &str, shape: &str) -> bool {
    text.len() == shape.len()
        && text.chars().zip(shape.chars()).all(|(ch, wanted)| {
            if wanted == '0' {
                ch.is_ascii_digit()
            } else {
                ch == wanted
            }
        })
}

fn within(text: &str, low: u32, high: u32) -> bool {
    text.parse::<u32>()
        .is_ok_and(|value| low <= value && value <= high)
}

fn is_date(text: &str) -> bool {
    if !has_shape(text, "0000-00-00") {
        return false;
    }
    let year = text[..4].parse::<u32>().unwrap_or(0);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match &text[5..7] {
        "02" if leap => 29,
        "02" => 28,
        "04" | "06" | "09" | "11" => 30,
        _ => 31,
    };
    within(&text[5..7], 1, 12) && within(&text[8..], 1, days)
}

fn is_time(text: &str) -> bool {
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    has_shape(clock, "00:00:00")
        && within(&clock[..2], 0, 23)
        && within(&clock[3..5], 0, 59)
        && within(&clock[6..], 0, 60)
        && fraction
            .is_none_or(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()))
}

fn is_moment(word: &str) -> bool {
    if is_date(word) || is_time(word) {
        return true;
    }
    if !word.is_ascii() || word.len() < 19 || !is_date(&word[..10]) {
        return false;
    }
    if !matches!(&word[10..11], "T" | "t" | " ") {
        return false;
    }
    let rest = &word[11..];
    if let Some(time) = rest.strip_suffix(['Z', 'z']) {
        return is_time(time);
    }
    if rest.len() > 6 {
        let (time, offset) = rest.split_at(rest.len() - 6);
        if (has_shape(offset, "+00:00") || has_shape(offset, "-00:00")) && is_time(time) {
            return within(&offset[1..3], 0, 23) && within(&offset[4..], 0, 59);
        }
    }
    is_time(rest)
}
