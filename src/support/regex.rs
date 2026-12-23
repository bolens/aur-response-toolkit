//! A linear-time regular expression matcher for the syntax this toolkit uses.
//!
//! Patterns run over hostile package data, so matching never backtracks. Its
//! cost is bounded by pattern size times input size. Matches are leftmost-first.
//! Syntax outside the supported subset is an error, never a silent mismatch.

use std::fmt;

const MAX_NESTING: usize = 100;
const MAX_INSTRUCTIONS: usize = 50_000;
const NO_POSITION: usize = usize::MAX;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid regular expression: {}", self.message)
    }
}

impl std::error::Error for Error {}

fn fail<T>(message: &str) -> Result<T, Error> {
    Err(Error {
        message: message.to_owned(),
    })
}

#[derive(Clone, Copy, Debug)]
enum Set {
    Range(u32, u32),
    Digit(bool),
    Space(bool),
    Word(bool),
}

#[derive(Clone, Debug)]
struct Class {
    negated: bool,
    sets: Vec<Set>,
}

impl Class {
    fn matches(&self, ch: char) -> bool {
        let mut found = false;
        for set in &self.sets {
            let hit = match *set {
                Set::Range(low, high) => low <= ch as u32 && ch as u32 <= high,
                Set::Digit(wanted) => is_digit(ch) == wanted,
                Set::Space(wanted) => ch.is_whitespace() == wanted,
                Set::Word(wanted) => is_word(ch) == wanted,
            };
            if hit {
                found = true;
                break;
            }
        }
        found != self.negated
    }
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit() || (!ch.is_ascii() && ch.is_numeric() && is_decimal(ch as u32))
}

fn is_word(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

/// Starts of the ten-digit runs that make up Unicode's decimal numbers.
fn is_decimal(code: u32) -> bool {
    for start in super::unicode_digits::DECIMAL_STARTS {
        if *start <= code && code < *start + 10 {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Assertion {
    TextStart,
    TextEnd,
    LineStart,
    LineEnd,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Class(Class),
    Assert(Assertion),
    Group(usize, Box<Node>),
    Concat(Vec<Node>),
    Alternate(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    ignore_case: bool,
    dot_all: bool,
    multi_line: bool,
    swap_greed: bool,
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    flags: Flags,
    groups: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.at += 1;
        }
        ch
    }

    fn eat(&mut self, wanted: char) -> bool {
        if self.peek() == Some(wanted) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn alternation(&mut self, depth: usize) -> Result<Node, Error> {
        if depth > MAX_NESTING {
            return fail("groups nest too deeply");
        }
        let outer = self.flags;
        let mut branches = Vec::new();
        loop {
            branches.push(self.concatenation(depth)?);
            if !self.eat('|') {
                break;
            }
        }
        self.flags = outer;
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Node::Empty))
        } else {
            Ok(Node::Alternate(branches))
        }
    }

    fn concatenation(&mut self, depth: usize) -> Result<Node, Error> {
        let mut nodes: Vec<Node> = Vec::new();
        // Inline flags such as `(?i)` are not something a quantifier can repeat.
        let mut repeatable = false;
        while let Some(ch) = self.peek() {
            match ch {
                '|' | ')' => break,
                '*' | '+' | '?' | '{' => {
                    if !repeatable {
                        return fail("nothing to repeat");
                    }
                    let (min, max) = self.quantifier()?;
                    let lazy = self.eat('?');
                    let node = nodes.pop().unwrap_or(Node::Empty);
                    nodes.push(Node::Repeat {
                        node: Box::new(node),
                        min,
                        max,
                        greedy: lazy == self.flags.swap_greed,
                    });
                }
                '(' => {
                    self.at += 1;
                    match self.group(depth)? {
                        Some(node) => {
                            nodes.push(node);
                            repeatable = true;
                        }
                        None => repeatable = false,
                    }
                }
                _ => {
                    nodes.push(self.atom()?);
                    repeatable = true;
                }
            }
        }
        match nodes.len() {
            0 => Ok(Node::Empty),
            1 => Ok(nodes.pop().unwrap_or(Node::Empty)),
            _ => Ok(Node::Concat(nodes)),
        }
    }

    fn quantifier(&mut self) -> Result<(u32, Option<u32>), Error> {
        match self.next() {
            Some('*') => Ok((0, None)),
            Some('+') => Ok((1, None)),
            Some('?') => Ok((0, Some(1))),
            _ => {
                let min = self.number()?;
                let max = if self.eat(',') {
                    if self.peek() == Some('}') {
                        None
                    } else {
                        Some(self.number()?)
                    }
                } else {
                    Some(min)
                };
                if !self.eat('}') {
                    return fail("unclosed counted repetition");
                }
                if max.is_some_and(|max| max < min) {
                    return fail("repetition range is reversed");
                }
                Ok((min, max))
            }
        }
    }

    fn number(&mut self) -> Result<u32, Error> {
        let mut value: u32 = 0;
        let mut digits = 0;
        while let Some(digit) = self.peek().and_then(|ch| ch.to_digit(10)) {
            self.at += 1;
            digits += 1;
            value = value * 10 + digit;
            if value > 1000 {
                return fail("repetition count is over 1000");
            }
        }
        if digits == 0 {
            return fail("repetition needs a number");
        }
        Ok(value)
    }

    /// Parses what follows `(`. Inline flags such as `(?i)` give no node.
    fn group(&mut self, depth: usize) -> Result<Option<Node>, Error> {
        let outer = self.flags;
        let mut index = None;
        if self.eat('?') {
            let named = match (self.peek(), self.peek_at(1)) {
                (Some('P'), Some('<')) => {
                    self.at += 2;
                    true
                }
                (Some('<'), Some('=' | '!')) => return fail("look-around is unsupported"),
                (Some('<'), _) => {
                    self.at += 1;
                    true
                }
                _ => false,
            };
            if named {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|ch| ch == '_' || ch.is_ascii_alphanumeric())
                {
                    self.at += 1;
                }
                if self.at == start || self.chars[start].is_ascii_digit() || !self.eat('>') {
                    return fail("invalid group name");
                }
                self.groups += 1;
                index = Some(self.groups);
            } else if self.inline_flags()? {
                return Ok(None);
            }
        } else {
            self.groups += 1;
            index = Some(self.groups);
        }
        let node = self.alternation(depth + 1)?;
        if !self.eat(')') {
            return fail("unclosed group");
        }
        self.flags = outer;
        Ok(Some(match index {
            Some(index) => Node::Group(index, Box::new(node)),
            None => node,
        }))
    }

    /// Reads `i-s)` or `i-s:`. True if the flags stand alone, as in `(?i)`.
    fn inline_flags(&mut self) -> Result<bool, Error> {
        let mut enabled = true;
        let mut seen = 0;
        loop {
            match self.next() {
                Some('i') => self.flags.ignore_case = enabled,
                Some('s') => self.flags.dot_all = enabled,
                Some('m') => self.flags.multi_line = enabled,
                Some('U') => self.flags.swap_greed = enabled,
                Some('-') if enabled => {
                    enabled = false;
                    seen = 0;
                    continue;
                }
                Some(')') if seen > 0 => return Ok(true),
                Some(':') if seen > 0 || enabled => return Ok(false),
                _ => return fail("unsupported group syntax"),
            }
            seen += 1;
        }
    }

    fn atom(&mut self) -> Result<Node, Error> {
        match self.next() {
            Some('.') => Ok(Node::Class(Class {
                negated: true,
                sets: if self.flags.dot_all {
                    Vec::new()
                } else {
                    vec![Set::Range(10, 10)]
                },
            })),
            Some('^') => Ok(Node::Assert(if self.flags.multi_line {
                Assertion::LineStart
            } else {
                Assertion::TextStart
            })),
            Some('$') => Ok(Node::Assert(if self.flags.multi_line {
                Assertion::LineEnd
            } else {
                Assertion::TextEnd
            })),
            Some('[') => self.class(),
            Some('\\') => {
                let assertion = match self.peek() {
                    Some('A') => Some(Assertion::TextStart),
                    Some('z') => Some(Assertion::TextEnd),
                    Some('b') if self.peek_at(1) != Some('{') => Some(Assertion::WordBoundary),
                    Some('B') => Some(Assertion::NotWordBoundary),
                    _ => None,
                };
                if let Some(assertion) = assertion {
                    self.at += 1;
                    return Ok(Node::Assert(assertion));
                }
                let set = self.escape()?;
                Ok(self.single(set))
            }
            Some(ch) => Ok(self.single(Set::Range(ch as u32, ch as u32))),
            None => Ok(Node::Empty),
        }
    }

    fn single(&self, set: Set) -> Node {
        let mut sets = vec![set];
        if self.flags.ignore_case {
            fold_case(&mut sets);
        }
        Node::Class(Class {
            negated: false,
            sets,
        })
    }

    fn escape(&mut self) -> Result<Set, Error> {
        let Some(ch) = self.next() else {
            return fail("trailing backslash");
        };
        let code = match ch {
            'd' => return Ok(Set::Digit(true)),
            'D' => return Ok(Set::Digit(false)),
            's' => return Ok(Set::Space(true)),
            'S' => return Ok(Set::Space(false)),
            'w' => return Ok(Set::Word(true)),
            'W' => return Ok(Set::Word(false)),
            'n' => 10,
            't' => 9,
            'r' => 13,
            'f' => 12,
            'v' => 11,
            'a' => 7,
            'x' => self.hex(2)?,
            'u' => self.hex(4)?,
            'U' => self.hex(8)?,
            '<' | '>' => return fail("unsupported escape"),
            _ if ch.is_ascii_punctuation() => ch as u32,
            _ => return fail("unsupported escape"),
        };
        Ok(Set::Range(code, code))
    }

    fn hex(&mut self, width: usize) -> Result<u32, Error> {
        let braced = self.eat('{');
        let mut value: u32 = 0;
        let mut digits = 0;
        while braced || digits < width {
            let Some(digit) = self.peek().and_then(|ch| ch.to_digit(16)) else {
                break;
            };
            self.at += 1;
            digits += 1;
            if digits > 8 {
                return fail("invalid hexadecimal escape");
            }
            value = (value << 4) | digit;
        }
        let complete = if braced {
            digits > 0 && self.eat('}')
        } else {
            digits == width
        };
        if !complete || char::from_u32(value).is_none() {
            return fail("invalid hexadecimal escape");
        }
        Ok(value)
    }

    fn class(&mut self) -> Result<Node, Error> {
        let negated = self.eat('^');
        let mut sets = Vec::new();
        let mut first = true;
        loop {
            let Some(ch) = self.next() else {
                return fail("unclosed character class");
            };
            if ch == ']' && !first {
                break;
            }
            first = false;
            if ch == '[' {
                if self.peek() != Some(':') {
                    return fail("nested character classes are unsupported");
                }
                self.posix_class(&mut sets)?;
                continue;
            }
            if matches!(ch, '&' | '~' | '-') && self.peek() == Some(ch) {
                return fail("character class operators are unsupported");
            }
            let low = if ch == '\\' {
                self.escape()?
            } else {
                Set::Range(ch as u32, ch as u32)
            };
            let ranged =
                self.peek() == Some('-') && !matches!(self.peek_at(1), Some(']' | '-') | None);
            if !ranged {
                sets.push(low);
                continue;
            }
            self.at += 1;
            let high = match self.next() {
                Some('\\') => self.escape()?,
                Some('[') => return fail("nested character classes are unsupported"),
                Some(ch) => Set::Range(ch as u32, ch as u32),
                None => return fail("unclosed character class"),
            };
            match (low, high) {
                (Set::Range(low, _), Set::Range(high, _)) if low <= high => {
                    sets.push(Set::Range(low, high));
                }
                _ => return fail("invalid character class range"),
            }
        }
        if self.flags.ignore_case {
            fold_case(&mut sets);
        }
        Ok(Node::Class(Class { negated, sets }))
    }

    /// Parses `:alpha:]` after the class's inner `[`.
    fn posix_class(&mut self, sets: &mut Vec<Set>) -> Result<(), Error> {
        self.at += 1;
        let mut name = String::new();
        while let Some(ch) = self.peek() {
            if !ch.is_ascii_lowercase() {
                break;
            }
            name.push(ch);
            self.at += 1;
        }
        if !self.eat(':') || !self.eat(']') {
            return fail("invalid named character class");
        }
        let ranges: &[(char, char)] = match name.as_str() {
            "alnum" => &[('0', '9'), ('A', 'Z'), ('a', 'z')],
            "alpha" => &[('A', 'Z'), ('a', 'z')],
            "ascii" => &[('\0', '\x7f')],
            "blank" => &[('\t', '\t'), (' ', ' ')],
            "cntrl" => &[('\0', '\x1f'), ('\x7f', '\x7f')],
            "digit" => &[('0', '9')],
            "graph" => &[('!', '~')],
            "lower" => &[('a', 'z')],
            "print" => &[(' ', '~')],
            "punct" => &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')],
            "space" => &[('\t', '\r'), (' ', ' ')],
            "upper" => &[('A', 'Z')],
            "word" => &[('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')],
            "xdigit" => &[('0', '9'), ('A', 'F'), ('a', 'f')],
            _ => return fail("unknown named character class"),
        };
        for (low, high) in ranges {
            sets.push(Set::Range(*low as u32, *high as u32));
        }
        Ok(())
    }
}

/// Adds the other cases of each range's members.
fn fold_case(sets: &mut Vec<Set>) {
    let mut added = Vec::new();
    for set in sets.iter() {
        let Set::Range(low, high) = *set else {
            continue;
        };
        let upper_low = low.max('A' as u32);
        let upper_high = high.min('Z' as u32);
        if upper_low <= upper_high {
            added.push(Set::Range(upper_low + 32, upper_high + 32));
        }
        let lower_low = low.max('a' as u32);
        let lower_high = high.min('z' as u32);
        if lower_low <= lower_high {
            added.push(Set::Range(lower_low - 32, lower_high - 32));
        }
        let holds = |ch: char| low <= ch as u32 && ch as u32 <= high;
        // Unicode folds the Kelvin sign with `k` and the long s with `s`.
        if holds('k') || holds('K') {
            added.push(Set::Range(0x212a, 0x212a));
        }
        if holds('s') || holds('S') {
            added.push(Set::Range(0x017f, 0x017f));
        }
        if holds('\u{212a}') {
            added.push(Set::Range('k' as u32, 'k' as u32));
            added.push(Set::Range('K' as u32, 'K' as u32));
        }
        if holds('\u{17f}') {
            added.push(Set::Range('s' as u32, 's' as u32));
            added.push(Set::Range('S' as u32, 'S' as u32));
        }
        if low == high && low > 127 {
            if let Some(ch) = char::from_u32(low) {
                for other in ch.to_lowercase() {
                    if ch.to_lowercase().count() == 1 {
                        added.push(Set::Range(other as u32, other as u32));
                    }
                }
                for other in ch.to_uppercase() {
                    if ch.to_uppercase().count() == 1 {
                        added.push(Set::Range(other as u32, other as u32));
                    }
                }
            }
        }
    }
    sets.extend(added);
}

#[derive(Clone, Debug)]
enum Instruction {
    Class(Class),
    Assert(Assertion),
    Save(usize),
    Jump(usize),
    /// Tries the first target before the second.
    Split(usize, usize),
    Match,
}

struct Compiler {
    program: Vec<Instruction>,
}

impl Compiler {
    fn push(&mut self, instruction: Instruction) -> Result<usize, Error> {
        if self.program.len() >= MAX_INSTRUCTIONS {
            return fail("pattern is too large");
        }
        self.program.push(instruction);
        Ok(self.program.len() - 1)
    }

    fn node(&mut self, node: &Node) -> Result<(), Error> {
        match node {
            Node::Empty => {}
            Node::Class(class) => {
                self.push(Instruction::Class(class.clone()))?;
            }
            Node::Assert(assertion) => {
                self.push(Instruction::Assert(*assertion))?;
            }
            Node::Group(index, node) => {
                self.push(Instruction::Save(index * 2))?;
                self.node(node)?;
                self.push(Instruction::Save(index * 2 + 1))?;
            }
            Node::Concat(nodes) => {
                for node in nodes {
                    self.node(node)?;
                }
            }
            Node::Alternate(branches) => {
                let mut exits = Vec::new();
                for (position, branch) in branches.iter().enumerate() {
                    if position + 1 == branches.len() {
                        self.node(branch)?;
                        break;
                    }
                    let split = self.push(Instruction::Split(0, 0))?;
                    self.node(branch)?;
                    exits.push(self.push(Instruction::Jump(0))?);
                    let next = self.program.len();
                    self.program[split] = Instruction::Split(split + 1, next);
                }
                let end = self.program.len();
                for exit in exits {
                    self.program[exit] = Instruction::Jump(end);
                }
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.repeat(node, *min, *max, *greedy)?,
        }
        Ok(())
    }

    fn repeat(
        &mut self,
        node: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    ) -> Result<(), Error> {
        // The last required copy of an unbounded repetition loops back on itself.
        let copies = if max.is_none() && min > 0 {
            min - 1
        } else {
            min
        };
        for _ in 0..copies {
            self.node(node)?;
        }
        let split = |inside: usize, after: usize| {
            if greedy {
                Instruction::Split(inside, after)
            } else {
                Instruction::Split(after, inside)
            }
        };
        match max {
            None if min == 0 && !can_be_empty(node) => {
                let start = self.push(Instruction::Split(0, 0))?;
                self.node(node)?;
                self.push(Instruction::Jump(start))?;
                let end = self.program.len();
                self.program[start] = split(start + 1, end);
            }
            // `x*` is `(?:x+)?` if `x` can be empty, so that an empty pass
            // still sets the groups inside.
            None => {
                let skip = if min == 0 {
                    Some(self.push(Instruction::Split(0, 0))?)
                } else {
                    None
                };
                let start = self.program.len();
                self.node(node)?;
                let again = self.push(Instruction::Split(0, 0))?;
                let end = self.program.len();
                self.program[again] = split(start, end);
                if let Some(skip) = skip {
                    self.program[skip] = split(start, end);
                }
            }
            Some(max) => {
                let mut splits = Vec::new();
                for _ in min..max {
                    splits.push(self.push(Instruction::Split(0, 0))?);
                    self.node(node)?;
                }
                let end = self.program.len();
                for start in splits {
                    self.program[start] = split(start + 1, end);
                }
            }
        }
        Ok(())
    }
}

fn can_be_empty(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Assert(_) => true,
        Node::Class(_) => false,
        Node::Group(_, node) => can_be_empty(node),
        Node::Concat(nodes) => nodes.iter().all(can_be_empty),
        Node::Alternate(branches) => branches.iter().any(can_be_empty),
        Node::Repeat { node, min, .. } => *min == 0 || can_be_empty(node),
    }
}

/// The threads alive at one position, in order of priority.
struct Threads {
    order: Vec<usize>,
    member: Vec<bool>,
    slots: Vec<usize>,
}

impl Threads {
    fn new(instructions: usize, width: usize) -> Self {
        Self {
            order: Vec::new(),
            member: vec![false; instructions],
            slots: vec![NO_POSITION; instructions * width],
        }
    }

    fn clear(&mut self) {
        for instruction in &self.order {
            self.member[*instruction] = false;
        }
        self.order.clear();
    }
}

enum Step {
    Visit(usize),
    Restore(usize, usize),
}

#[derive(Clone, Debug)]
pub struct Regex {
    program: Vec<Instruction>,
    slots: usize,
    /// Which ASCII characters can begin a match, or `None` if one can be empty.
    first: Option<Vec<bool>>,
    /// Whether a match can begin only where the text does.
    anchored: bool,
}

pub struct Captures<'a> {
    text: &'a str,
    slots: Vec<usize>,
}

impl<'a> Captures<'a> {
    pub fn get(&self, index: usize) -> Option<&'a str> {
        let start = *self.slots.get(index * 2)?;
        let end = *self.slots.get(index * 2 + 1)?;
        if start == NO_POSITION || end == NO_POSITION {
            None
        } else {
            self.text.get(start..end)
        }
    }
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Self, Error> {
        let mut parser = Parser {
            chars: pattern.chars().collect(),
            at: 0,
            flags: Flags::default(),
            groups: 0,
        };
        let node = parser.alternation(0)?;
        if parser.at != parser.chars.len() {
            return fail("unopened group");
        }
        let mut compiler = Compiler {
            program: Vec::new(),
        };
        compiler.node(&Node::Group(0, Box::new(node)))?;
        compiler.push(Instruction::Match)?;
        let first = first_characters(&compiler.program);
        let anchored = is_anchored(&compiler.program);
        Ok(Self {
            program: compiler.program,
            slots: (parser.groups + 1) * 2,
            first,
            anchored,
        })
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.search(text, 0, 0, &mut 0).is_some()
    }

    pub fn captures<'a>(&self, text: &'a str) -> Option<Captures<'a>> {
        self.search(text, 0, self.slots, &mut 0)
            .map(|slots| Captures { text, slots })
    }

    /// Replaces each match with literal text.
    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        let mut output = String::new();
        let mut copied = 0;
        let mut from = 0;
        let mut previous_end = NO_POSITION;
        while from <= text.len() {
            let Some(slots) = self.search(text, from, 2, &mut 0) else {
                break;
            };
            let (start, end) = (slots[0], slots[1]);
            // An empty match right after another match does not count.
            if start == end && previous_end == start {
                from = next_boundary(text, end);
                continue;
            }
            output.push_str(&text[copied..start]);
            output.push_str(replacement);
            copied = end;
            previous_end = end;
            from = if start == end {
                next_boundary(text, end)
            } else {
                end
            };
        }
        output.push_str(&text[copied..]);
        output
    }

    /// Finds the leftmost match at or after `from`, keeping `width` slots.
    /// Adds to `work` how many threads it ran, which bounds the time it took.
    fn search(
        &self,
        text: &str,
        from: usize,
        width: usize,
        work: &mut usize,
    ) -> Option<Vec<usize>> {
        let mut now = Threads::new(self.program.len(), width);
        let mut next = Threads::new(self.program.len(), width);
        let mut stack = Vec::new();
        let mut found: Option<Vec<usize>> = None;
        // The slots of the thread that is being followed.
        let mut slots = vec![NO_POSITION; width];
        let mut position = from;
        let mut before = text[..from].chars().next_back();
        loop {
            if now.order.is_empty() {
                if found.is_some() || (self.anchored && position > 0) {
                    break;
                }
                if let Some(first) = &self.first {
                    let start = skip(text, position, first);
                    if start == text.len() {
                        break;
                    }
                    if start != position {
                        position = start;
                        before = text[..position].chars().next_back();
                    }
                }
            }
            let current = text[position..].chars().next();
            if found.is_none() && self.can_begin(current) {
                slots.fill(NO_POSITION);
                self.follow(
                    &mut now, &mut stack, 0, position, before, current, &mut slots,
                );
            }
            let after = position + current.map_or(0, char::len_utf8);
            let ahead = text[after..].chars().next();
            next.clear();
            *work += now.order.len();
            for place in 0..now.order.len() {
                let at = now.order[place];
                match &self.program[at] {
                    Instruction::Match => {
                        found = Some(now.slots[at * width..(at + 1) * width].to_vec());
                        if width == 0 {
                            return found;
                        }
                        // Every later thread has a lower priority.
                        break;
                    }
                    Instruction::Class(class) if current.is_some_and(|ch| class.matches(ch)) => {
                        slots.copy_from_slice(&now.slots[at * width..(at + 1) * width]);
                        self.follow(
                            &mut next,
                            &mut stack,
                            at + 1,
                            after,
                            current,
                            ahead,
                            &mut slots,
                        );
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut now, &mut next);
            if current.is_none() {
                break;
            }
            before = current;
            position = after;
        }
        found
    }

    /// False only if no match begins with this character.
    fn can_begin(&self, ch: Option<char>) -> bool {
        match (&self.first, ch) {
            (None, _) => true,
            (Some(first), Some(ch)) => !ch.is_ascii() || first[ch as usize],
            (Some(_), None) => false,
        }
    }

    /// Adds the threads that `start` reaches without reading a character.
    #[allow(clippy::too_many_arguments)]
    fn follow(
        &self,
        threads: &mut Threads,
        stack: &mut Vec<Step>,
        start: usize,
        position: usize,
        before: Option<char>,
        after: Option<char>,
        slots: &mut [usize],
    ) {
        stack.push(Step::Visit(start));
        while let Some(step) = stack.pop() {
            let at = match step {
                Step::Restore(slot, value) => {
                    slots[slot] = value;
                    continue;
                }
                Step::Visit(at) => at,
            };
            if threads.member[at] {
                continue;
            }
            threads.member[at] = true;
            threads.order.push(at);
            match &self.program[at] {
                Instruction::Jump(target) => stack.push(Step::Visit(*target)),
                Instruction::Split(first, second) => {
                    stack.push(Step::Visit(*second));
                    stack.push(Step::Visit(*first));
                }
                Instruction::Save(slot) => {
                    if *slot < slots.len() {
                        stack.push(Step::Restore(*slot, slots[*slot]));
                        slots[*slot] = position;
                    }
                    stack.push(Step::Visit(at + 1));
                }
                Instruction::Assert(assertion) => {
                    if holds(*assertion, before, after) {
                        stack.push(Step::Visit(at + 1));
                    }
                }
                Instruction::Class(_) | Instruction::Match => {
                    let width = slots.len();
                    threads.slots[at * width..(at + 1) * width].copy_from_slice(slots);
                }
            }
        }
    }
}

fn holds(assertion: Assertion, before: Option<char>, after: Option<char>) -> bool {
    match assertion {
        Assertion::TextStart => before.is_none(),
        Assertion::TextEnd => after.is_none(),
        Assertion::LineStart => before.is_none() || before == Some('\n'),
        Assertion::LineEnd => after.is_none() || after == Some('\n'),
        Assertion::WordBoundary => before.is_some_and(is_word) != after.is_some_and(is_word),
        Assertion::NotWordBoundary => before.is_some_and(is_word) == after.is_some_and(is_word),
    }
}

fn next_boundary(text: &str, position: usize) -> usize {
    position
        + text
            .get(position..)
            .and_then(|rest| rest.chars().next())
            .map_or(1, char::len_utf8)
}

/// The next position that could begin a match. Other alphabets always could.
fn skip(text: &str, from: usize, first: &[bool]) -> usize {
    let bytes = text.as_bytes();
    let mut position = from;
    while position < bytes.len() {
        let byte = bytes[position];
        if byte >= 128 || first[byte as usize] {
            break;
        }
        position += 1;
    }
    position
}

fn first_characters(program: &[Instruction]) -> Option<Vec<bool>> {
    let mut first = vec![false; 128];
    let mut seen = vec![false; program.len()];
    let mut stack = vec![0];
    while let Some(at) = stack.pop() {
        if seen[at] {
            continue;
        }
        seen[at] = true;
        match &program[at] {
            Instruction::Match => return None,
            Instruction::Jump(target) => stack.push(*target),
            Instruction::Split(one, two) => {
                stack.push(*one);
                stack.push(*two);
            }
            Instruction::Save(_) | Instruction::Assert(_) => stack.push(at + 1),
            Instruction::Class(class) => {
                for code in 0..128_u8 {
                    if class.matches(code as char) {
                        first[code as usize] = true;
                    }
                }
            }
        }
    }
    Some(first)
}

fn is_anchored(program: &[Instruction]) -> bool {
    for instruction in program {
        match instruction {
            Instruction::Save(_) => {}
            Instruction::Assert(assertion) => return *assertion == Assertion::TextStart,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::Regex;

    #[test]
    fn work_is_linear_in_hostile_input() {
        for (pattern, unit) in [
            ("(a*)*b", "a"),
            ("(a|aa)+$", "a"),
            ("(?:x+x+)+y", "x"),
            ("(a?){50}a{50}b", "a"),
            (r"npm (ci|install).*(--a|--b).*z", "npm ci --a "),
        ] {
            let regex = Regex::new(pattern).unwrap();
            let text = unit.repeat(4_000) + "!";
            let mut work = 0;
            assert!(regex.search(&text, 0, 0, &mut work).is_none());
            assert!(work <= regex.program.len() * (text.len() + 1), "{pattern}");
        }
    }
}
