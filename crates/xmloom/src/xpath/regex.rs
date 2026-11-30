//! Backtracking regular expression engine implementing the XPath/XSD regex dialect.

use crate::error::*;
use std::collections::HashSet;
use unicode_general_category::{get_general_category, GeneralCategory as GC};

#[derive(Clone, Debug)]
enum ClassItem {
    Range(char, char),
    Cat(String, bool),
    Block(String, bool),
    Multi(char), // s S d D w W i I c C
    Sub(Box<Class>),
}

#[derive(Clone, Debug)]
struct Class {
    neg: bool,
    items: Vec<ClassItem>,
    subtract: Option<Box<Class>>,
}

#[derive(Clone, Debug)]
enum Node {
    Char(char),
    Any,
    Class(Box<Class>),
    Start,
    End,
    Group(Box<Node>, Option<usize>),
    Alt(Vec<Node>),
    Concat(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>, bool),
    Backref(usize),
    Empty,
}

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(usize),
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Start,
    End,
    Backref(usize),
    Mark(usize),
    Progress(usize),
    Match,
}

#[derive(Clone, Debug, Default)]
pub struct Flags {
    pub s: bool,
    pub m: bool,
    pub i: bool,
    pub x: bool,
    pub q: bool,
}

pub fn parse_flags(f: &str) -> XResult<Flags> {
    let mut fl = Flags::default();
    for c in f.chars() {
        match c {
            's' => fl.s = true,
            'm' => fl.m = true,
            'i' => fl.i = true,
            'x' => fl.x = true,
            'q' => fl.q = true,
            _ => {
                return Err(XError::new(
                    "FORX0001",
                    format!("Invalid regular expression flag '{}'", c),
                ))
            }
        }
    }
    Ok(fl)
}

#[derive(Debug)]
pub struct Regex {
    prog: Vec<Inst>,
    classes: Vec<Class>,
    pub ngroups: usize,
    flags: Flags,
    nmarks: usize,
}

fn rxerr<T>(m: impl Into<String>) -> XResult<T> {
    Err(XError::new("FORX0002", m))
}

struct P {
    c: Vec<char>,
    i: usize,
    ngroups: usize,
    closed_groups: HashSet<usize>,
    xmode: bool,
}

impl P {
    fn peek(&mut self) -> Option<char> {
        if self.xmode {
            while self.i < self.c.len() && matches!(self.c[self.i], ' ' | '\t' | '\n' | '\r') {
                self.i += 1;
            }
        }
        self.c.get(self.i).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }
    fn regex(&mut self) -> XResult<Node> {
        let mut alts = vec![self.branch()?];
        while self.peek() == Some('|') {
            self.i += 1;
            alts.push(self.branch()?);
        }
        if alts.len() == 1 {
            Ok(alts.pop().unwrap())
        } else {
            Ok(Node::Alt(alts))
        }
    }
    fn branch(&mut self) -> XResult<Node> {
        let mut v = vec![];
        loop {
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => v.push(self.piece()?),
            }
        }
        if v.len() == 1 {
            Ok(v.pop().unwrap())
        } else if v.is_empty() {
            Ok(Node::Empty)
        } else {
            Ok(Node::Concat(v))
        }
    }
    fn piece(&mut self) -> XResult<Node> {
        let atom = self.atom()?;
        let mut node = atom;
        loop {
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.i += 1;
                    (0, None)
                }
                Some('+') => {
                    self.i += 1;
                    (1, None)
                }
                Some('?') => {
                    self.i += 1;
                    (0, Some(1))
                }
                Some('{') => {
                    self.i += 1;
                    let mut n = String::new();
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            n.push(c);
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                    if n.is_empty() {
                        return rxerr("Invalid quantifier");
                    }
                    let min: u32 = n
                        .parse()
                        .map_err(|_| XError::new("FORX0002", "quantifier too large"))?;
                    let max;
                    if self.peek() == Some(',') {
                        self.i += 1;
                        let mut m = String::new();
                        while let Some(c) = self.peek() {
                            if c.is_ascii_digit() {
                                m.push(c);
                                self.i += 1;
                            } else {
                                break;
                            }
                        }
                        max = if m.is_empty() {
                            None
                        } else {
                            Some(
                                m.parse::<u32>()
                                    .map_err(|_| XError::new("FORX0002", "quantifier too large"))?,
                            )
                        };
                    } else {
                        max = Some(min);
                    }
                    if self.next() != Some('}') {
                        return rxerr("Invalid quantifier");
                    }
                    if let Some(m) = max {
                        if m < min {
                            return rxerr("Invalid quantifier range");
                        }
                    }
                    (min, max)
                }
                _ => return Ok(node),
            };
            let greedy = if self.peek() == Some('?') {
                self.i += 1;
                false
            } else {
                true
            };
            if matches!(node, Node::Start | Node::End) && false {
                return rxerr("quantifier on anchor");
            }
            node = Node::Repeat(Box::new(node), min, max, greedy);
            // XSD does not allow stacked quantifiers like a**, but XPath allows a*? only
            match self.peek() {
                Some('*') | Some('+') | Some('?') | Some('{') => {
                    return rxerr("Multiple quantifiers")
                }
                _ => return Ok(node),
            }
        }
    }
    fn atom(&mut self) -> XResult<Node> {
        let c = self
            .next()
            .ok_or_else(|| XError::new("FORX0002", "Unexpected end of regex"))?;
        match c {
            '.' => Ok(Node::Any),
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '(' => {
                let cap =
                    if self.c.get(self.i) == Some(&'?') && self.c.get(self.i + 1) == Some(&':') {
                        self.i += 2;
                        None
                    } else {
                        self.ngroups += 1;
                        Some(self.ngroups)
                    };
                let inner = self.regex()?;
                if self.next() != Some(')') {
                    return rxerr("Missing ')'");
                }
                if let Some(g) = cap {
                    self.closed_groups.insert(g);
                }
                Ok(Node::Group(Box::new(inner), cap))
            }
            ')' => rxerr("Unmatched ')'"),
            '[' => {
                let cl = self.class_body()?;
                Ok(Node::Class(Box::new(cl)))
            }
            ']' => rxerr("Unmatched ']'"),
            '{' | '}' => rxerr("Unescaped brace"),
            '*' | '+' | '?' => rxerr("Quantifier without operand"),
            '\\' => self.escape(false),
            c => Ok(Node::Char(c)),
        }
    }
    fn escape(&mut self, in_class: bool) -> XResult<Node> {
        let c = self
            .c
            .get(self.i)
            .copied()
            .ok_or_else(|| XError::new("FORX0002", "Trailing backslash"))?;
        self.i += 1;
        match c {
            'n' => Ok(Node::Char('\n')),
            'r' => Ok(Node::Char('\r')),
            't' => Ok(Node::Char('\t')),
            '\\' | '|' | '.' | '?' | '*' | '+' | '(' | ')' | '{' | '}' | '-' | '[' | ']' | '^'
            | '$' => Ok(Node::Char(c)),
            's' | 'S' | 'd' | 'D' | 'w' | 'W' | 'i' | 'I' | 'c' | 'C' => {
                Ok(Node::Class(Box::new(Class {
                    neg: false,
                    items: vec![ClassItem::Multi(c)],
                    subtract: None,
                })))
            }
            'p' | 'P' => {
                if self.c.get(self.i) != Some(&'{') {
                    return rxerr("Expected '{' after \\p");
                }
                self.i += 1;
                let mut name = String::new();
                loop {
                    match self.c.get(self.i) {
                        Some('}') => {
                            self.i += 1;
                            break;
                        }
                        Some(ch) => {
                            name.push(*ch);
                            self.i += 1;
                        }
                        None => return rxerr("Unterminated \\p{"),
                    }
                }
                let neg = c == 'P';
                let item = if let Some(b) = name.strip_prefix("Is") {
                    if !valid_block(b) {
                        return rxerr(format!("Unknown Unicode block '{}'", b));
                    }
                    ClassItem::Block(b.to_string(), neg)
                } else {
                    if !valid_category(&name) {
                        return rxerr(format!("Unknown Unicode category '{}'", name));
                    }
                    ClassItem::Cat(name, neg)
                };
                Ok(Node::Class(Box::new(Class {
                    neg: false,
                    items: vec![item],
                    subtract: None,
                })))
            }
            '0'..='9' if !in_class => {
                if c == '0' {
                    return rxerr("Invalid back-reference \\0");
                }
                let mut n = (c as u8 - b'0') as usize;
                // multi-digit if the group exists
                while let Some(d) = self.c.get(self.i) {
                    if d.is_ascii_digit() {
                        let m = n * 10 + (*d as u8 - b'0') as usize;
                        if m <= self.ngroups {
                            n = m;
                            self.i += 1;
                            continue;
                        }
                    }
                    break;
                }
                if n > self.ngroups || !self.closed_groups.contains(&n) {
                    return rxerr(format!(
                        "Back-reference \\{} to a non-existent or unclosed group",
                        n
                    ));
                }
                Ok(Node::Backref(n))
            }
            _ => rxerr(format!("Invalid escape '\\{}'", c)),
        }
    }
    fn class_body(&mut self) -> XResult<Class> {
        let mut cl = Class {
            neg: false,
            items: vec![],
            subtract: None,
        };
        if self.c.get(self.i) == Some(&'^') {
            self.i += 1;
            cl.neg = true;
        }
        let mut first = true;
        loop {
            let c = match self.c.get(self.i) {
                Some(c) => *c,
                None => return rxerr("Unterminated character class"),
            };
            if self.xmode && matches!(c, ' ' | '\t' | '\n' | '\r') {
                self.i += 1;
                continue;
            }
            if c == ']' && !first {
                self.i += 1;
                break;
            }
            if c == ']' && first {
                return rxerr("Empty character class");
            }
            if c == '-' && self.c.get(self.i + 1) == Some(&'[') {
                // subtraction
                self.i += 2;
                let sub = self.class_body()?;
                cl.subtract = Some(Box::new(sub));
                if self.c.get(self.i) != Some(&']') {
                    return rxerr("Character class subtraction must be last");
                }
                self.i += 1;
                break;
            }
            first = false;
            // single char or escape
            let start: Option<char>;
            if c == '\\' {
                self.i += 1;
                let n = self.escape(true)?;
                match n {
                    Node::Char(ch) => start = Some(ch),
                    Node::Class(inner) => {
                        cl.items.extend(inner.items.into_iter());
                        continue;
                    }
                    _ => return rxerr("Invalid escape in character class"),
                }
            } else if c == '[' {
                return rxerr("Unescaped '[' in character class");
            } else {
                self.i += 1;
                if c == '-' {
                    // '-' allowed at start or end only
                    let nxt = self.c.get(self.i).copied();
                    let prev_is_start = cl.items.is_empty();
                    if !(prev_is_start || nxt == Some(']')) {
                        return rxerr("Invalid '-' in character class");
                    }
                }
                start = Some(c);
            }
            let s = start.unwrap();
            // range?
            if self.c.get(self.i) == Some(&'-')
                && self
                    .c
                    .get(self.i + 1)
                    .map(|x| *x != ']' && *x != '[')
                    .unwrap_or(false)
            {
                self.i += 1;
                let e = self.c[self.i];
                let end = if e == '\\' {
                    self.i += 1;
                    match self.escape(true)? {
                        Node::Char(ch) => ch,
                        _ => return rxerr("Invalid range end in character class"),
                    }
                } else {
                    if e == '[' {
                        return rxerr("Invalid range");
                    }
                    self.i += 1;
                    e
                };
                if end < s {
                    return rxerr("Invalid range in character class");
                }
                cl.items.push(ClassItem::Range(s, end));
            } else {
                cl.items.push(ClassItem::Range(s, s));
            }
        }
        Ok(cl)
    }
}

fn valid_category(n: &str) -> bool {
    matches!(
        n,
        "L" | "Lu"
            | "Ll"
            | "Lt"
            | "Lm"
            | "Lo"
            | "M"
            | "Mn"
            | "Mc"
            | "Me"
            | "N"
            | "Nd"
            | "Nl"
            | "No"
            | "P"
            | "Pc"
            | "Pd"
            | "Ps"
            | "Pe"
            | "Pi"
            | "Pf"
            | "Po"
            | "Z"
            | "Zs"
            | "Zl"
            | "Zp"
            | "S"
            | "Sm"
            | "Sc"
            | "Sk"
            | "So"
            | "C"
            | "Cc"
            | "Cf"
            | "Co"
            | "Cn"
    )
}

fn norm_block(s: &str) -> String {
    s.chars()
        .filter(|c| *c != ' ' && *c != '_')
        .collect::<String>()
        .to_lowercase()
}

thread_local! {
    static BLOCKS: HashSet<String> = {
        let mut s = HashSet::new();
        let mut c = 0u32;
        while c <= 0x10FFFF {
            if let Some(ch) = char::from_u32(c) {
                if let Some(b) = unicode_blocks::find_unicode_block(ch) {
                    s.insert(norm_block(b.name()));
                }
            }
            c += 16;
        }
        for alias in ["greek", "combiningmarksforsymbols", "privateuse", "highprivateusesurrogates", "highsurrogates", "lowsurrogates", "cyrillicsupplementary"] {
            s.insert(alias.to_string());
        }
        s
    };
}

fn valid_block(name: &str) -> bool {
    let n = norm_block(name);
    BLOCKS.with(|b| b.contains(&n))
}

fn block_matches(name: &str, c: char) -> bool {
    let n = norm_block(name);
    let cp = c as u32;
    match n.as_str() {
        "greek" => return (0x370..=0x3FF).contains(&cp),
        "combiningmarksforsymbols" => return (0x20D0..=0x20FF).contains(&cp),
        "privateuse" => {
            return (0xE000..=0xF8FF).contains(&cp) || (0xF0000..=0x10FFFF).contains(&cp)
        }
        "cyrillicsupplementary" => return (0x500..=0x52F).contains(&cp),
        _ => {}
    }
    match unicode_blocks::find_unicode_block(c) {
        Some(b) => norm_block(b.name()) == n,
        None => false,
    }
}

fn cat_matches(name: &str, c: char) -> bool {
    let g = get_general_category(c);
    let ab = gc_abbr(g);
    if name.len() == 1 {
        ab.starts_with(name)
    } else {
        ab == name
    }
}

fn gc_abbr(g: GC) -> &'static str {
    g.abbreviation()
}

fn multi_matches(m: char, c: char) -> bool {
    match m {
        's' => matches!(c, ' ' | '\t' | '\n' | '\r'),
        'S' => !matches!(c, ' ' | '\t' | '\n' | '\r'),
        'd' => cat_matches("Nd", c),
        'D' => !cat_matches("Nd", c),
        'w' => !(cat_matches("P", c) || cat_matches("Z", c) || cat_matches("C", c)),
        'W' => cat_matches("P", c) || cat_matches("Z", c) || cat_matches("C", c),
        'i' => crate::xml::parser::is_name_start(c),
        'I' => !crate::xml::parser::is_name_start(c),
        'c' => crate::xml::parser::is_name_char(c),
        'C' => !crate::xml::parser::is_name_char(c),
        _ => false,
    }
}

fn case_variants(c: char) -> [char; 3] {
    let l = c
        .to_lowercase()
        .next()
        .filter(|_| c.to_lowercase().count() == 1)
        .unwrap_or(c);
    let u = c
        .to_uppercase()
        .next()
        .filter(|_| c.to_uppercase().count() == 1)
        .unwrap_or(c);
    [c, l, u]
}

impl Class {
    fn matches_raw(&self, c: char) -> bool {
        let mut m = self.items.iter().any(|it| match it {
            ClassItem::Range(a, b) => *a <= c && c <= *b,
            ClassItem::Cat(n, neg) => cat_matches(n, c) != *neg,
            ClassItem::Block(n, neg) => block_matches(n, c) != *neg,
            ClassItem::Multi(x) => multi_matches(*x, c),
            ClassItem::Sub(cl) => cl.matches_raw(c),
        });
        if self.neg {
            m = !m;
        }
        if m {
            if let Some(s) = &self.subtract {
                if s.matches_raw(c) {
                    return false;
                }
            }
        }
        m
    }
    fn matches(&self, c: char, ci: bool) -> bool {
        if !ci {
            return self.matches_raw(c);
        }
        let v = case_variants(c);
        if self.neg {
            // for negated classes, the character matches if no case variant is in the positive set
            let pos = Class {
                neg: false,
                items: self.items.clone(),
                subtract: self.subtract.clone(),
            };
            return !v.iter().any(|x| pos.matches_raw(*x));
        }
        v.iter().any(|x| self.matches_raw(*x))
    }
}

struct Compiler {
    prog: Vec<Inst>,
    classes: Vec<Class>,
    nmarks: usize,
}

impl Compiler {
    fn emit(&mut self, i: Inst) -> usize {
        self.prog.push(i);
        self.prog.len() - 1
    }
    fn compile(&mut self, n: &Node) -> XResult<()> {
        match n {
            Node::Empty => {}
            Node::Char(c) => {
                self.emit(Inst::Char(*c));
            }
            Node::Any => {
                self.emit(Inst::Any);
            }
            Node::Class(c) => {
                self.classes.push((**c).clone());
                let i = self.classes.len() - 1;
                self.emit(Inst::Class(i));
            }
            Node::Start => {
                self.emit(Inst::Start);
            }
            Node::End => {
                self.emit(Inst::End);
            }
            Node::Backref(n) => {
                self.emit(Inst::Backref(*n));
            }
            Node::Group(inner, cap) => {
                if let Some(g) = cap {
                    self.emit(Inst::Save(2 * g));
                    self.compile(inner)?;
                    self.emit(Inst::Save(2 * g + 1));
                } else {
                    self.compile(inner)?;
                }
            }
            Node::Concat(v) => {
                for x in v {
                    self.compile(x)?;
                }
            }
            Node::Alt(v) => {
                let mut jumps = vec![];
                for (k, x) in v.iter().enumerate() {
                    if k + 1 < v.len() {
                        let split = self.emit(Inst::Split(0, 0));
                        self.compile(x)?;
                        jumps.push(self.emit(Inst::Jmp(0)));
                        let next = self.prog.len();
                        self.prog[split] = Inst::Split(split + 1, next);
                    } else {
                        self.compile(x)?;
                    }
                }
                let end = self.prog.len();
                for j in jumps {
                    self.prog[j] = Inst::Jmp(end);
                }
            }
            Node::Repeat(inner, min, max, greedy) => {
                if *min > 1000 || max.map(|m| m > 1000).unwrap_or(false) {
                    return Err(XError::new("FORX0002", "Quantifier too large"));
                }
                for _ in 0..*min {
                    self.compile(inner)?;
                }
                match max {
                    None => {
                        // star loop with progress check
                        let mark = self.nmarks;
                        self.nmarks += 1;
                        let l1 = self.emit(Inst::Split(0, 0));
                        self.emit(Inst::Mark(mark));
                        self.compile(inner)?;
                        self.emit(Inst::Progress(mark));
                        self.emit(Inst::Jmp(l1));
                        let l3 = self.prog.len();
                        self.prog[l1] = if *greedy {
                            Inst::Split(l1 + 1, l3)
                        } else {
                            Inst::Split(l3, l1 + 1)
                        };
                    }
                    Some(mx) => {
                        let extra = mx - min;
                        let mut splits = vec![];
                        for _ in 0..extra {
                            let s = self.emit(Inst::Split(0, 0));
                            splits.push(s);
                            self.compile(inner)?;
                        }
                        let end = self.prog.len();
                        for s in splits {
                            self.prog[s] = if *greedy {
                                Inst::Split(s + 1, end)
                            } else {
                                Inst::Split(end, s + 1)
                            };
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn node_matches_empty(n: &Node) -> bool {
    match n {
        Node::Empty | Node::Start | Node::End => true,
        Node::Char(_) | Node::Any | Node::Class(_) => false,
        Node::Backref(_) => true,
        Node::Group(i, _) => node_matches_empty(i),
        Node::Alt(v) => v.iter().any(node_matches_empty),
        Node::Concat(v) => v.iter().all(node_matches_empty),
        Node::Repeat(i, min, _, _) => *min == 0 || node_matches_empty(i),
    }
}

impl Regex {
    pub fn new(pattern: &str, flags: &str) -> XResult<Regex> {
        let fl = parse_flags(flags)?;
        let node = if fl.q {
            Node::Concat(pattern.chars().map(Node::Char).collect())
        } else {
            let mut p = P {
                c: pattern.chars().collect(),
                i: 0,
                ngroups: 0,
                closed_groups: HashSet::new(),
                xmode: fl.x,
            };
            let n = p.regex()?;
            if p.peek().is_some() {
                return rxerr("Unmatched ')' in regex");
            }
            let ng = p.ngroups;
            let mut c = Compiler {
                prog: vec![],
                classes: vec![],
                nmarks: 0,
            };
            c.compile(&n)?;
            c.emit(Inst::Match);
            return Ok(Regex {
                prog: c.prog,
                classes: c.classes,
                ngroups: ng,
                flags: fl,
                nmarks: c.nmarks,
            });
        };
        let mut c = Compiler {
            prog: vec![],
            classes: vec![],
            nmarks: 0,
        };
        c.compile(&node)?;
        c.emit(Inst::Match);
        Ok(Regex {
            prog: c.prog,
            classes: c.classes,
            ngroups: 0,
            flags: fl,
            nmarks: c.nmarks,
        })
    }

    /// Does the regex match the empty string?
    pub fn matches_empty(&self) -> bool {
        self.find_at(&[], 0).is_some()
    }

    /// Find a match starting at or after `start`. Returns capture positions (char indices).
    pub fn find_at(&self, text: &[char], start: usize) -> Option<Vec<Option<usize>>> {
        let mut s = start;
        loop {
            if let Some(caps) = self.match_here(text, s) {
                return Some(caps);
            }
            if s >= text.len() {
                return None;
            }
            s += 1;
        }
    }

    fn char_eq(&self, p: char, c: char) -> bool {
        if p == c {
            return true;
        }
        if self.flags.i {
            let a = case_variants(p);
            let b = case_variants(c);
            return a.iter().any(|x| b.contains(x));
        }
        false
    }

    fn match_here(&self, text: &[char], start: usize) -> Option<Vec<Option<usize>>> {
        let ncap = 2 * (self.ngroups + 1);
        let mut caps: Vec<Option<usize>> = vec![None; ncap];
        let mut marks: Vec<usize> = vec![usize::MAX; self.nmarks];
        enum Bt {
            Alt(usize, usize),
            Cap(usize, Option<usize>),
            Mark(usize, usize),
        }
        let mut stack: Vec<Bt> = Vec::new();
        let mut pc = 0;
        let mut pos = start;
        let mut steps: u64 = 0;
        caps[0] = Some(start);
        loop {
            steps += 1;
            if steps > 50_000_000 {
                return None;
            }
            let ok = match &self.prog[pc] {
                Inst::Match => {
                    caps[1] = Some(pos);
                    return Some(caps);
                }
                Inst::Char(c) => {
                    if pos < text.len() && self.char_eq(*c, text[pos]) {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Any => {
                    if pos < text.len()
                        && (self.flags.s || (text[pos] != '\n' && text[pos] != '\r'))
                    {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Class(i) => {
                    if pos < text.len() && self.classes[*i].matches(text[pos], self.flags.i) {
                        pos += 1;
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Start => {
                    if pos == 0 || (self.flags.m && text[pos - 1] == '\n') {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::End => {
                    if pos == text.len() || (self.flags.m && text[pos] == '\n') {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Split(a, b) => {
                    stack.push(Bt::Alt(*b, pos));
                    pc = *a;
                    true
                }
                Inst::Jmp(a) => {
                    pc = *a;
                    true
                }
                Inst::Save(n) => {
                    stack.push(Bt::Cap(*n, caps[*n]));
                    caps[*n] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Mark(m) => {
                    stack.push(Bt::Mark(*m, marks[*m]));
                    marks[*m] = pos;
                    pc += 1;
                    true
                }
                Inst::Progress(m) => {
                    if marks[*m] == pos {
                        false
                    } else {
                        pc += 1;
                        true
                    }
                }
                Inst::Backref(n) => {
                    match (caps[2 * n], caps[2 * n + 1]) {
                        (Some(s), Some(e)) => {
                            let len = e - s;
                            if pos + len <= text.len()
                                && (0..len).all(|k| self.char_eq(text[s + k], text[pos + k]))
                            {
                                pos += len;
                                pc += 1;
                                true
                            } else {
                                false
                            }
                        }
                        _ => {
                            // unset group matches empty string
                            pc += 1;
                            true
                        }
                    }
                }
            };
            if !ok {
                // backtrack
                loop {
                    match stack.pop() {
                        None => return None,
                        Some(Bt::Alt(npc, npos)) => {
                            pc = npc;
                            pos = npos;
                            break;
                        }
                        Some(Bt::Cap(n, v)) => caps[n] = v,
                        Some(Bt::Mark(m, v)) => marks[m] = v,
                    }
                }
            }
        }
    }

    pub fn is_match(&self, s: &str) -> bool {
        let chars: Vec<char> = s.chars().collect();
        self.find_at(&chars, 0).is_some()
    }
}

/// Validate a replacement string and expand it for a match.
pub fn expand_replacement(
    rep: &[char],
    caps: &[Option<usize>],
    text: &[char],
    ngroups: usize,
    literal: bool,
) -> XResult<String> {
    let mut out = String::new();
    if literal {
        out.extend(rep.iter());
        return Ok(out);
    }
    let mut i = 0;
    while i < rep.len() {
        let c = rep[i];
        if c == '\\' {
            match rep.get(i + 1) {
                Some('\\') => out.push('\\'),
                Some('$') => out.push('$'),
                _ => {
                    return Err(XError::new(
                        "FORX0004",
                        "Invalid escape in replacement string",
                    ))
                }
            }
            i += 2;
        } else if c == '$' {
            let mut j = i + 1;
            if j >= rep.len() || !rep[j].is_ascii_digit() {
                return Err(XError::new("FORX0004", "Invalid '$' in replacement string"));
            }
            let mut n = (rep[j] as u8 - b'0') as usize;
            j += 1;
            while j < rep.len() && rep[j].is_ascii_digit() {
                let m = n * 10 + (rep[j] as u8 - b'0') as usize;
                if m > ngroups {
                    break;
                }
                n = m;
                j += 1;
            }
            if n <= ngroups {
                if let (Some(s), Some(e)) = (
                    caps.get(2 * n).copied().flatten(),
                    caps.get(2 * n + 1).copied().flatten(),
                ) {
                    out.extend(text[s..e].iter());
                }
            }
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    Ok(out)
}

pub fn check_replacement(rep: &str, literal: bool) -> XResult<()> {
    if literal {
        return Ok(());
    }
    let r: Vec<char> = rep.chars().collect();
    let mut i = 0;
    while i < r.len() {
        if r[i] == '\\' {
            if !matches!(r.get(i + 1), Some('\\') | Some('$')) {
                return Err(XError::new(
                    "FORX0004",
                    "Invalid escape in replacement string",
                ));
            }
            i += 2;
        } else if r[i] == '$' {
            if !r.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return Err(XError::new("FORX0004", "Invalid '$' in replacement string"));
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    Ok(())
}

pub fn literal_flag(flags: &str) -> bool {
    flags.contains('q')
}

pub fn node_is_empty_matchable(r: &Regex) -> bool {
    let _ = node_matches_empty;
    r.matches_empty()
}
