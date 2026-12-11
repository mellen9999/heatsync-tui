//! the boolean expressions of a rule (match type `expr`), the extension's grammar:
//!   or := and (('||'|'or') and)*    and := unary (('&&'|'and') unary)*    unary := ('!'|'not') unary
//!   primary := '(' or ')' | term    term := first|action|reply|cheer | FIELD ':' VALUE | 'bits' OP NUMBER
//!   FIELD := user badge type msgtype contains has regex     VALUE := "quoted" | bareword
//! one that does not parse is no rule (it is dropped and the others still run).

use super::pat::{safe_regex, Pat};
use super::Line;
use crate::{Message, Platform};

const MAX_EXPR: usize = 512;
const MAX_TOKENS: usize = 256;
const MAX_DEPTH: usize = 40;

/// what kind of line a `first` / `action` / `reply` / `cheer` flag or a `type:` term names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    First,
    Action,
    Reply,
    Cheer,
}

impl Ty {
    /// `short_first`: an expression also says `first`; a msgtype rule says only `first-message`.
    pub fn parse(v: &str, short_first: bool) -> Option<Ty> {
        match v {
            "first-message" => Some(Ty::First),
            "first" if short_first => Some(Ty::First),
            "action" => Some(Ty::Action),
            "reply" => Some(Ty::Reply),
            "cheer" => Some(Ty::Cheer),
            _ => None,
        }
    }

    pub fn holds(self, m: &Message) -> bool {
        match self {
            Ty::First => m.extra.first,
            Ty::Action => m.extra.action,
            Ty::Reply => m.reply_to.is_some(),
            Ty::Cheer => m.extra.bits > 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
}

/// an `@` in front of a name is not part of it.
pub fn bare(u: &str) -> &str {
    u.strip_prefix('@').unwrap_or(u)
}

/// does the line carry the badge set `v` (lowercase)? a youtube moderator is `mod` too.
pub fn has_badge(m: &Message, v: &str) -> bool {
    m.badges.iter().any(|b| {
        b.set.eq_ignore_ascii_case(v)
            || (v == "mod"
                && m.platform == Platform::Youtube
                && b.set.eq_ignore_ascii_case("moderator"))
    })
}

/// is the line from `v` (lowercase, no `@`)? a line with no name never meets a user rule.
pub fn is_user(m: &Message, v: &str) -> bool {
    !m.user.is_empty() && bare(&m.user).to_lowercase() == v
}

#[derive(Clone, Debug)]
pub enum Node {
    Or(Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Not(Box<Node>),
    Flag(Ty),
    User(String),
    Badge(String),
    Type(Option<Ty>),
    Contains(String),
    Re(Pat),
    Bits(Cmp, f64),
}

impl Node {
    pub fn eval(&self, l: &Line) -> bool {
        match self {
            Node::Or(a, b) => a.eval(l) || b.eval(l),
            Node::And(a, b) => a.eval(l) && b.eval(l),
            Node::Not(x) => !x.eval(l),
            Node::Flag(t) => t.holds(l.m),
            Node::User(v) => is_user(l.m, v),
            Node::Badge(v) => has_badge(l.m, v),
            Node::Type(t) => t.is_some_and(|t| t.holds(l.m)),
            Node::Contains(v) => l.low().contains(v.as_str()),
            Node::Re(re) => re.is_match(l.head),
            Node::Bits(c, n) => {
                let b = f64::from(l.m.extra.bits);
                match c {
                    Cmp::Gt => b > *n,
                    Cmp::Ge => b >= *n,
                    Cmp::Lt => b < *n,
                    Cmp::Le => b <= *n,
                    Cmp::Eq => b == *n,
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Open,
    Close,
    Bang,
    Colon,
    And,
    Or,
    Op(Cmp),
    Str(String),
    Word(String),
}

fn tokens(src: &str) -> Option<Vec<Tok>> {
    if src.chars().count() > MAX_EXPR {
        return None;
    }
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        let at = |k: usize| c.get(i + k).copied();
        match c[i] {
            ' ' | '\t' | '\n' => i += 1,
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            '!' => {
                out.push(Tok::Bang);
                i += 1;
            }
            ':' => {
                out.push(Tok::Colon);
                i += 1;
            }
            '&' if at(1) == Some('&') => {
                out.push(Tok::And);
                i += 2;
            }
            '|' if at(1) == Some('|') => {
                out.push(Tok::Or);
                i += 2;
            }
            '>' | '<' | '=' => {
                let (op, n) = match (c[i], at(1)) {
                    ('>', Some('=')) => (Cmp::Ge, 2),
                    ('<', Some('=')) => (Cmp::Le, 2),
                    ('=', Some('=')) => (Cmp::Eq, 2),
                    ('>', _) => (Cmp::Gt, 1),
                    ('<', _) => (Cmp::Lt, 1),
                    // a lone = is not an operator
                    _ => return None,
                };
                out.push(Tok::Op(op));
                i += n;
            }
            '"' => {
                let end = c[i + 1..].iter().position(|&x| x == '"')?;
                out.push(Tok::Str(c[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
            }
            _ => {
                let w: String = c[i..]
                    .iter()
                    .take_while(|x| !" \t\n():!\"<>=&|".contains(**x))
                    .collect();
                // a lone & or | cannot start a word
                if w.is_empty() {
                    return None;
                }
                i += w.chars().count();
                out.push(Tok::Word(w));
            }
        }
        if out.len() > MAX_TOKENS {
            return None;
        }
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(w))
    }

    fn or(&mut self, d: usize) -> Option<Node> {
        if d > MAX_DEPTH {
            return None;
        }
        let mut n = self.and(d + 1)?;
        while self.peek() == Some(&Tok::Or) || self.word("or") {
            self.next();
            n = Node::Or(Box::new(n), Box::new(self.and(d + 1)?));
        }
        Some(n)
    }

    fn and(&mut self, d: usize) -> Option<Node> {
        if d > MAX_DEPTH {
            return None;
        }
        let mut n = self.unary(d + 1)?;
        while self.peek() == Some(&Tok::And) || self.word("and") {
            self.next();
            n = Node::And(Box::new(n), Box::new(self.unary(d + 1)?));
        }
        Some(n)
    }

    fn unary(&mut self, d: usize) -> Option<Node> {
        if d > MAX_DEPTH {
            return None;
        }
        if self.peek() == Some(&Tok::Bang) || self.word("not") {
            self.next();
            return Some(Node::Not(Box::new(self.unary(d + 1)?)));
        }
        self.primary(d + 1)
    }

    fn primary(&mut self, d: usize) -> Option<Node> {
        if d > MAX_DEPTH {
            return None;
        }
        if self.peek() == Some(&Tok::Open) {
            self.next();
            let e = self.or(d + 1)?;
            return (self.next()? == Tok::Close).then_some(e);
        }
        self.term()
    }

    fn term(&mut self) -> Option<Node> {
        let Some(Tok::Word(w)) = self.next() else {
            return None;
        };
        let kw = w.to_lowercase();
        if kw == "bits" && matches!(self.peek(), Some(Tok::Op(_))) {
            let Some(Tok::Op(c)) = self.next() else {
                return None;
            };
            let Some(Tok::Word(n)) = self.next() else {
                return None;
            };
            return n
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(|n| Node::Bits(c, n));
        }
        if self.peek() == Some(&Tok::Colon) {
            if ![
                "user", "badge", "type", "msgtype", "contains", "has", "regex",
            ]
            .contains(&kw.as_str())
            {
                return None;
            }
            self.next();
            let (Some(Tok::Word(v)) | Some(Tok::Str(v))) = self.next() else {
                return None;
            };
            return match kw.as_str() {
                "user" => Some(Node::User(bare(&v.to_lowercase()).to_owned())),
                "badge" => Some(Node::Badge(v.to_lowercase())),
                "type" | "msgtype" => Some(Node::Type(Ty::parse(&v.to_lowercase(), true))),
                "contains" | "has" => Some(Node::Contains(v.to_lowercase())),
                _ => safe_regex(&v, true).map(Node::Re),
            };
        }
        match kw.as_str() {
            "first" => Some(Node::Flag(Ty::First)),
            "action" => Some(Node::Flag(Ty::Action)),
            "reply" => Some(Node::Flag(Ty::Reply)),
            "cheer" => Some(Node::Flag(Ty::Cheer)),
            _ => None,
        }
    }
}

/// an expression as a tree. `None` = it does not parse (empty, malformed, too long, too deep).
pub fn parse(src: &str) -> Option<Node> {
    let toks = tokens(src)?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks, pos: 0 };
    let n = p.or(0)?;
    (p.pos == p.toks.len()).then_some(n)
}
