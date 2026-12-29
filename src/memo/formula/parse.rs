//! Reads a formula as a tree. Notion writes them the same way, so that formulas from there mean the same here.

use std::str::FromStr;

use uuid::Uuid;

use super::{Mistake, function::Function};

/// How deep a formula goes, in parentheses as well as in long chains.
const MAX_DEPTH: usize = 100;
/// Stands for what the user means with a name, before anybody has looked for it.
const UNKNOWN: Uuid = Uuid::nil();

/// A part of a formula, with the byte at which it begins.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub at: usize,
    pub part: Part,
    depth: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(String),
    Number(f64),
    Flag(bool),
    List(Vec<Node>),
    /// Something that `let` has named, or `current` and `index`.
    Name(String),
    /// What a page has in a property. Without a page, it is the row that the formula belongs to.
    Property {
        of: Option<Box<Node>>,
        name: String,
        id: Uuid,
        /// Where the name ends in the formula. It begins where the part does.
        end: usize,
    },
    Call(Function, Vec<Node>),
    Let(Vec<(String, Node)>, Box<Node>),
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    Number(f64),
    Name(String),
    Sign(&'static str),
    End,
}

/// Longer ones come first, because they begin like shorter ones.
const SIGNS: [&str; 24] = [
    "==", "!=", ">=", "<=", "&&", "||", "(", ")", "[", "]", ",", ".", "?", ":", "+", "-", "*", "/", "%", "^", "!", ">", "<", "=",
];

struct Reader {
    /// Each with the bytes at which it begins and ends.
    tokens: Vec<(usize, usize, Token)>,
    place: usize,
    depth: usize,
}

fn tokens(text: &str) -> Result<Vec<(usize, usize, Token)>, Mistake> {
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let rest = &text[at..];
        let is_part_of_name = |sign: char| sign.is_alphanumeric() || sign == '_';
        if sign.is_whitespace() {
            at += sign.len_utf8();
        } else if rest.starts_with("/*") {
            at += rest.find("*/").ok_or(Mistake::new("설명이 끝나지 않습니다", at))? + 2;
        } else if sign == '"' {
            let (read, length) = read_text(rest).ok_or(Mistake::new("따옴표가 닫히지 않습니다", at))?;
            tokens.push((at, at + length, Token::Text(read)));
            at += length;
        } else if sign.is_ascii_digit() {
            let length = length_of_number(rest);
            let number = rest[..length].parse().map_err(|_| Mistake::new("숫자를 읽을 수 없습니다", at))?;
            tokens.push((at, at + length, Token::Number(number)));
            at += length;
        } else if is_part_of_name(sign) {
            let length = rest.find(|sign| !is_part_of_name(sign)).unwrap_or(rest.len());
            tokens.push((at, at + length, Token::Name(rest[..length].to_owned())));
            at += length;
        } else {
            let known = SIGNS.iter().find(|known| rest.starts_with(**known));
            let known = known.ok_or(Mistake::new("모르는 글자입니다", at))?;
            tokens.push((at, at + known.len(), Token::Sign(known)));
            at += known.len();
        }
    }
    tokens.push((at, at, Token::End));
    Ok(tokens)
}

/// Reads a text in quotes, and tells how many bytes it takes up with them.
fn read_text(text: &str) -> Option<(String, usize)> {
    let mut read = String::new();
    let mut signs = text.char_indices().skip(1);
    while let Some((at, sign)) = signs.next() {
        match sign {
            '"' => return Some((read, at + 1)),
            '\\' => match signs.next()?.1 {
                'n' => read.push('\n'),
                't' => read.push('\t'),
                sign @ ('"' | '\\') => read.push(sign),
                // Patterns need these as they are.
                other => read.extend(['\\', other]),
            },
            sign => read.push(sign),
        }
    }
    None
}

fn length_of_number(text: &str) -> usize {
    let digits = |text: &str| text.find(|sign: char| !sign.is_ascii_digit()).unwrap_or(text.len());
    let whole = digits(text);
    match text[whole..].strip_prefix('.').map(digits) {
        // A point without digits calls a function.
        Some(fraction) if fraction > 0 => whole + 1 + fraction,
        _ => whole,
    }
}

impl Node {
    fn new(at: usize, part: Part) -> Result<Self, Mistake> {
        let deepest = |nodes: &[Self]| nodes.iter().map(|node| node.depth).max().unwrap_or(0);
        let below = match &part {
            Part::Text(_) | Part::Number(_) | Part::Flag(_) | Part::Name(_) => 0,
            Part::List(nodes) | Part::Call(_, nodes) => deepest(nodes),
            Part::Property { of, .. } => of.as_ref().map_or(0, |node| node.depth),
            Part::Let(named, node) => named.iter().map(|(_, node)| node.depth).max().unwrap_or(0).max(node.depth),
        };
        if below >= MAX_DEPTH {
            return Err(Mistake::new("수식이 너무 깊습니다", at));
        }
        Ok(Self {
            at,
            part,
            depth: below + 1,
        })
    }
}

impl Reader {
    fn token(&self) -> &Token {
        &self.tokens[self.place].2
    }

    fn at(&self) -> usize {
        self.tokens[self.place].0
    }

    fn next(&mut self) -> Token {
        let token = self.token().clone();
        // The last one stays where it is.
        self.place = (self.place + 1).min(self.tokens.len() - 1);
        token
    }

    fn takes(&mut self, sign: &str) -> bool {
        let is_there = matches!(self.token(), Token::Sign(known) if *known == sign);
        if is_there {
            self.next();
        }
        is_there
    }

    /// Reads one of the words that mean the same as a sign.
    fn takes_word(&mut self, word: &str) -> bool {
        let is_called = matches!(&self.tokens.get(self.place + 1), Some((_, _, Token::Sign("("))));
        // `not` stands before something, and the others stand between two things.
        let is_there = matches!(self.token(), Token::Name(name) if name == word) && (word != "not" || !is_called);
        if is_there {
            self.next();
        }
        is_there
    }

    fn expect(&mut self, sign: &'static str) -> Result<(), Mistake> {
        if self.takes(sign) {
            Ok(())
        } else {
            Err(Mistake::owned(format!("여기에 {sign} 가 있어야 합니다"), self.at()))
        }
    }

    fn expression(&mut self) -> Result<Node, Mistake> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Mistake::new("수식이 너무 깊습니다", self.at()));
        }
        let at = self.at();
        let condition = self.binary(0)?;
        let node = if self.takes("?") {
            let yes = self.expression()?;
            self.expect(":")?;
            let no = self.expression()?;
            Node::new(at, Part::Call(Function::If, vec![condition, yes, no]))?
        } else {
            condition
        };
        self.depth -= 1;
        Ok(node)
    }

    /// Which function stands here between two parts, if it binds as strongly as the level says.
    fn operator(&mut self, level: usize) -> Option<Function> {
        const LEVELS: [&[(&str, Function)]; 6] = [
            &[("||", Function::Or)],
            &[("&&", Function::And)],
            &[("==", Function::Equal), ("!=", Function::Unequal)],
            &[
                (">=", Function::AtLeast),
                ("<=", Function::AtMost),
                (">", Function::Above),
                ("<", Function::Below),
            ],
            &[("+", Function::Add), ("-", Function::Subtract)],
            &[("*", Function::Multiply), ("/", Function::Divide), ("%", Function::Mod)],
        ];
        let operators = LEVELS.get(level)?;
        let found = operators.iter().find(|(sign, _)| self.takes(sign));
        found.map(|(_, function)| *function).or_else(|| match level {
            0 if self.takes_word("or") => Some(Function::Or),
            1 if self.takes_word("and") => Some(Function::And),
            _ => None,
        })
    }

    fn binary(&mut self, level: usize) -> Result<Node, Mistake> {
        const LAST_LEVEL: usize = 5;
        let below = |reader: &mut Self| {
            if level == LAST_LEVEL {
                reader.unary()
            } else {
                reader.binary(level + 1)
            }
        };
        let at = self.at();
        let mut left = below(self)?;
        while let Some(function) = self.operator(level) {
            let right = below(self)?;
            left = Node::new(at, Part::Call(function, vec![left, right]))?;
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Node, Mistake> {
        let at = self.at();
        let function = if self.takes("-") {
            Function::Negate
        } else if self.takes("!") || self.takes_word("not") {
            Function::Not
        } else {
            return self.power();
        };
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Mistake::new("수식이 너무 깊습니다", at));
        }
        let node = self.unary()?;
        self.depth -= 1;
        Node::new(at, Part::Call(function, vec![node]))
    }

    fn power(&mut self) -> Result<Node, Mistake> {
        let at = self.at();
        let base = self.postfix()?;
        if !self.takes("^") {
            return Ok(base);
        }
        // 2 ^ 3 ^ 2 is 2 ^ 9.
        let exponent = self.unary()?;
        Node::new(at, Part::Call(Function::Pow, vec![base, exponent]))
    }

    fn postfix(&mut self) -> Result<Node, Mistake> {
        let mut node = self.primary()?;
        while self.takes(".") {
            let at = self.at();
            let Token::Name(name) = self.next() else {
                return Err(Mistake::new("점 뒤에는 함수의 이름이 와야 합니다", at));
            };
            node = self.call(&name, at, Some(node))?;
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<Node, Mistake> {
        let at = self.at();
        let part = match self.next() {
            Token::Text(text) => Part::Text(text),
            Token::Number(number) => Part::Number(number),
            Token::Name(name) => match &*name {
                "true" => Part::Flag(true),
                "false" => Part::Flag(false),
                _ if matches!(self.token(), Token::Sign("(")) => return self.call(&name, at, None),
                _ => Part::Name(name),
            },
            Token::Sign("(") => {
                let node = self.expression()?;
                self.expect(")")?;
                return Ok(node);
            }
            Token::Sign("[") => Part::List(self.arguments("]")?),
            Token::End => return Err(Mistake::new("수식이 끝나지 않았습니다", at)),
            Token::Sign(_) => return Err(Mistake::new("여기에 올 수 없는 글자입니다", at)),
        };
        Node::new(at, part)
    }

    /// Reads parts with commas between them, up to the sign that closes them.
    fn arguments(&mut self, end: &'static str) -> Result<Vec<Node>, Mistake> {
        let mut nodes = Vec::new();
        while !self.takes(end) {
            if !nodes.is_empty() {
                self.expect(",")?;
                // One more comma does no harm.
                if self.takes(end) {
                    break;
                }
            }
            nodes.push(self.expression()?);
        }
        Ok(nodes)
    }

    /// Reads what is in the parentheses of a function. Something before a point is the first part of it.
    fn call(&mut self, name: &str, at: usize, first: Option<Node>) -> Result<Node, Mistake> {
        if first.is_none() || matches!(self.token(), Token::Sign("(")) {
            self.expect("(")?;
        } else {
            return Err(Mistake::owned(format!("{name} 뒤에 괄호가 있어야 합니다"), at));
        }
        match name {
            "prop" => return self.property(at, first),
            "let" | "lets" => return self.names(name == "let", at),
            _ => {}
        }
        let function = Function::from_str(name).ok().filter(|function| function.has_name());
        let function = function.ok_or_else(|| Mistake::owned(format!("{name} 은 없는 함수입니다"), at))?;
        let mut nodes: Vec<_> = first.into_iter().collect();
        nodes.extend(self.arguments(")")?);
        let (least, most) = function.arity();
        if nodes.len() < least || nodes.len() > most {
            return Err(Mistake::owned(format!("{name} 에 넣을 것의 수가 맞지 않습니다"), at));
        }
        Node::new(at, Part::Call(function, nodes))
    }

    fn property(&mut self, at: usize, of: Option<Node>) -> Result<Node, Mistake> {
        let (from, end, token) = self.tokens[self.place].clone();
        let Token::Text(name) = token else {
            return Err(Mistake::new("prop 에는 속성의 이름을 따옴표로 넣습니다", at));
        };
        self.next();
        self.expect(")")?;
        let part = Part::Property {
            of: of.map(Box::new),
            name,
            id: UNKNOWN,
            end,
        };
        Node::new(from, part)
    }

    /// Reads `let(name, value, result)`, and `lets` with as many names as there are.
    fn names(&mut self, is_one: bool, at: usize) -> Result<Node, Mistake> {
        let mut named = Vec::new();
        loop {
            let is_name = matches!(self.tokens.get(self.place + 1), Some((_, _, Token::Sign(","))));
            let has_enough = is_one && !named.is_empty();
            let name = match self.token() {
                Token::Name(name) if is_name && !has_enough => name.clone(),
                _ if named.is_empty() => return Err(Mistake::new("먼저 이름과 값을 넣습니다", self.at())),
                _ => break,
            };
            self.next();
            self.expect(",")?;
            named.push((name, self.expression()?));
            self.expect(",")?;
        }
        let result = self.expression()?;
        self.takes(",");
        self.expect(")")?;
        Node::new(at, Part::Let(named, Box::new(result)))
    }
}

pub fn parse(text: &str) -> Result<Node, Mistake> {
    let mut reader = Reader {
        tokens: tokens(text)?,
        place: 0,
        depth: 0,
    };
    let node = reader.expression()?;
    match reader.token() {
        Token::End => Ok(node),
        _ => Err(Mistake::new("수식이 여기서 끝나야 합니다", reader.at())),
    }
}
