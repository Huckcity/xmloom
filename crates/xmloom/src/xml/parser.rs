//! A namespace-aware XML 1.0 parser with internal/external DTD support for
//! entities, default attributes and ID typing.

use super::tree::*;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct ParseError {
    pub msg: String,
    pub line: usize,
    pub col: usize,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "XML parse error at line {} column {}: {}",
            self.line, self.col, self.msg
        )
    }
}

#[derive(Clone, Default)]
pub struct ParseOptions {
    /// base URI of the document (used for external entities/DTD)
    pub base_uri: Option<String>,
    /// load external DTD subset and external entities from the filesystem
    pub load_external: bool,
    /// strip all whitespace-only text nodes
    pub strip_whitespace: bool,
    /// treat the input as an external parsed entity / fragment (multiple roots, text allowed)
    pub fragment: bool,
    /// namespace-aware (false = names kept as lexical local names)
    pub namespaces: bool,
    pub xml11: bool,
}

#[derive(Clone)]
enum Entity {
    Internal(String),
    External {
        system: String,
        base: Option<String>,
    },
    Unparsed {
        system: String,
        public: Option<String>,
    },
}

#[derive(Clone, Debug)]
struct AttDef {
    name: String,
    atype: String,
    default: Option<String>,
}

struct Dtd {
    entities: HashMap<String, Entity>,
    pentities: HashMap<String, Entity>,
    attlists: HashMap<String, Vec<AttDef>>,
}

pub fn decode_bytes(b: &[u8]) -> Result<String, String> {
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(b[3..].to_vec()).map_err(|e| e.to_string());
    }
    if b.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16(&u).map_err(|e| e.to_string());
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16(&u).map_err(|e| e.to_string());
    }
    if b.starts_with(&[0x3C, 0x00, 0x3F, 0x00]) {
        let u: Vec<u16> = b
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16(&u).map_err(|e| e.to_string());
    }
    if b.starts_with(&[0x00, 0x3C, 0x00, 0x3F]) {
        let u: Vec<u16> = b
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16(&u).map_err(|e| e.to_string());
    }
    // look at encoding declaration
    let head = &b[..b.len().min(200)];
    let head_s = String::from_utf8_lossy(head).to_lowercase();
    if head_s.starts_with("<?xml") {
        if let Some(i) = head_s.find("encoding") {
            let rest = &head_s[i + 8..];
            let rest = rest.trim_start().trim_start_matches('=').trim_start();
            let q = rest.chars().next().unwrap_or('"');
            let enc: String = rest[1..].chars().take_while(|c| *c != q).collect();
            match enc.as_str() {
                "iso-8859-1" | "latin1" | "latin-1" | "iso_8859-1" | "windows-1252" | "cp1252" => {
                    return Ok(b.iter().map(|&c| c as char).collect());
                }
                "us-ascii" | "ascii" => {
                    if b.iter().any(|&c| c > 127) {
                        return Err("non-ASCII byte in US-ASCII document".into());
                    }
                }
                _ => {}
            }
        }
    }
    String::from_utf8(b.to_vec()).map_err(|_| "invalid UTF-8 in document".to_string())
}

pub fn is_name_start(c: char) -> bool {
    matches!(c, ':' | 'A'..='Z' | '_' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}
pub fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}
pub fn is_ncname_start(c: char) -> bool {
    c != ':' && is_name_start(c)
}
pub fn is_ncname_char(c: char) -> bool {
    c != ':' && is_name_char(c)
}
pub fn is_ncname(s: &str) -> bool {
    let mut it = s.chars();
    match it.next() {
        Some(c) if is_ncname_start(c) => it.all(is_ncname_char),
        _ => false,
    }
}
pub fn is_name(s: &str) -> bool {
    let mut it = s.chars();
    match it.next() {
        Some(c) if is_name_start(c) => it.all(is_name_char),
        _ => false,
    }
}
pub fn is_qname(s: &str) -> bool {
    match s.find(':') {
        Some(i) => is_ncname(&s[..i]) && is_ncname(&s[i + 1..]),
        None => is_ncname(s),
    }
}
pub fn is_xml_char(c: char, xml11: bool) -> bool {
    let cp = c as u32;
    if xml11 {
        return (0x1..=0xD7FF).contains(&cp)
            || (0xE000..=0xFFFD).contains(&cp)
            || (0x10000..=0x10FFFF).contains(&cp);
    }
    cp == 0x9
        || cp == 0xA
        || cp == 0xD
        || (0x20..=0xD7FF).contains(&cp)
        || (0xE000..=0xFFFD).contains(&cp)
        || (0x10000..=0x10FFFF).contains(&cp)
}

struct P<'a> {
    s: &'a str,
    pos: usize,
    opts: &'a ParseOptions,
    dtd: Rc<std::cell::RefCell<Dtd>>,
    b: &'a mut TreeBuilder,
    ns: Vec<(usize, String, String)>,
    depth: usize,
    expansion: usize,
    entity_stack: Vec<String>,
    in_external_entity: bool,
}

type R<T> = Result<T, String>;

fn normalize_newlines(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains('\r') {
        std::borrow::Cow::Owned(s.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

pub fn parse_document(text: &str, opts: &ParseOptions) -> Result<Rc<Document>, ParseError> {
    let norm = normalize_newlines(text);
    let mut b = TreeBuilder::new();
    let dtd = Rc::new(std::cell::RefCell::new(Dtd {
        entities: HashMap::new(),
        pentities: HashMap::new(),
        attlists: HashMap::new(),
    }));
    let mut p = P {
        s: &norm,
        pos: 0,
        opts,
        dtd: dtd.clone(),
        b: &mut b,
        ns: Vec::new(),
        depth: 0,
        expansion: 0,
        entity_stack: vec![],
        in_external_entity: false,
    };
    let r = if opts.fragment {
        p.parse_fragment()
    } else {
        p.parse_doc()
    };
    if let Err(msg) = r {
        let (line, col) = line_col(&norm, p.pos);
        return Err(ParseError { msg, line, col });
    }
    let doc = b.finish();
    let mut doc = doc;
    {
        let d = Rc::get_mut(&mut doc).unwrap();
        for (k, v) in dtd.borrow().entities.iter() {
            if let Entity::Unparsed { system, public } = v {
                let base = opts.base_uri.clone().unwrap_or_default();
                let sys = crate::uri::resolve(system, &base).unwrap_or(system.clone());
                d.unparsed_entities.insert(k.clone(), (sys, public.clone()));
            }
        }
    }
    if let Some(b) = &opts.base_uri {
        *doc.base_uri.borrow_mut() = Some(Rc::from(b.as_str()));
        *doc.uri.borrow_mut() = Some(Rc::from(b.as_str()));
    }
    Ok(doc)
}

fn line_col(s: &str, pos: usize) -> (usize, usize) {
    let pos = pos.min(s.len());
    let mut line = 1;
    let mut col = 1;
    for c in s[..pos].chars() {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }
    fn starts(&self, t: &str) -> bool {
        self.s[self.pos..].starts_with(t)
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.starts(t) {
            self.pos += t.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &str) -> R<()> {
        if self.eat(t) {
            Ok(())
        } else {
            Err(format!("expected '{}'", t))
        }
    }
    fn next_char(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }
    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
                self.pos += 1;
            } else {
                break;
            }
        }
        self.pos > start
    }
    fn name(&mut self) -> R<String> {
        let start = self.pos;
        match self.peek() {
            Some(c) if is_name_start(c) => {
                self.pos += c.len_utf8();
            }
            _ => return Err("expected a name".into()),
        }
        while let Some(c) = self.peek() {
            if is_name_char(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        Ok(self.s[start..self.pos].to_string())
    }
    fn quoted(&mut self) -> R<String> {
        let q = self.next_char().ok_or("unexpected end")?;
        if q != '"' && q != '\'' {
            return Err("expected quoted string".into());
        }
        let start = self.pos;
        let end = self.s[start..].find(q).ok_or("unterminated literal")? + start;
        self.pos = end + 1;
        Ok(self.s[start..end].to_string())
    }

    fn parse_doc(&mut self) -> R<()> {
        self.b.start_document();
        if self.starts("<?xml") && self.s[self.pos + 5..].starts_with(|c: char| c.is_whitespace()) {
            self.xml_decl()?;
        }
        self.misc()?;
        if self.starts("<!DOCTYPE") {
            self.doctype()?;
            self.misc()?;
        }
        if !self.starts("<") {
            return Err("document has no root element".into());
        }
        self.element()?;
        self.misc()?;
        if self.pos < self.s.len() {
            return Err("content after the document element".into());
        }
        self.b.end_document();
        Ok(())
    }
    fn parse_fragment(&mut self) -> R<()> {
        self.b.start_document();
        if self.starts("<?xml") && self.s[self.pos + 5..].starts_with(|c: char| c.is_whitespace()) {
            // text declaration
            let end = self.s[self.pos..]
                .find("?>")
                .ok_or("unterminated text declaration")?;
            self.pos += end + 2;
        }
        let r = self.content(true);
        r?;
        self.b.end_document();
        Ok(())
    }
    fn xml_decl(&mut self) -> R<()> {
        let end = self.s[self.pos..]
            .find("?>")
            .ok_or("unterminated XML declaration")?;
        let decl = &self.s[self.pos..self.pos + end];
        if !decl.contains("version") {
            return Err("XML declaration lacks version".into());
        }
        self.pos += end + 2;
        Ok(())
    }
    fn misc(&mut self) -> R<()> {
        loop {
            self.skip_ws();
            if self.starts("<!--") {
                self.comment()?;
            } else if self.starts("<?") {
                self.pi()?;
            } else {
                return Ok(());
            }
        }
    }
    fn comment(&mut self) -> R<()> {
        self.pos += 4;
        let end = self.s[self.pos..]
            .find("-->")
            .ok_or("unterminated comment")?;
        let text = &self.s[self.pos..self.pos + end];
        if text.contains("--") || text.ends_with('-') {
            return Err("'--' not allowed in comment".into());
        }
        let t = text.to_string();
        self.pos += end + 3;
        self.b.comment(&t);
        Ok(())
    }
    fn pi(&mut self) -> R<()> {
        self.pos += 2;
        let target = self.name()?;
        if target.eq_ignore_ascii_case("xml") {
            return Err("reserved PI target".into());
        }
        if target.contains(':') && self.opts.namespaces {
            return Err("colon in PI target".into());
        }
        let ws = self.skip_ws();
        let end = self.s[self.pos..]
            .find("?>")
            .ok_or("unterminated processing instruction")?;
        if !ws && end > 0 {
            return Err("missing space after PI target".into());
        }
        let data = self.s[self.pos..self.pos + end].to_string();
        self.pos += end + 2;
        self.b.pi(&target, &data);
        Ok(())
    }
    fn doctype(&mut self) -> R<()> {
        self.pos += 9;
        self.skip_ws();
        let _root = self.name()?;
        self.skip_ws();
        let mut system: Option<String> = None;
        if self.eat("SYSTEM") {
            self.skip_ws();
            system = Some(self.quoted()?);
        } else if self.eat("PUBLIC") {
            self.skip_ws();
            let _pubid = self.quoted()?;
            self.skip_ws();
            system = Some(self.quoted()?);
        }
        self.skip_ws();
        if self.eat("[") {
            let start = self.pos;
            // find matching ] respecting quotes and comments
            let end = self.find_subset_end()?;
            let subset = self.s[start..end].to_string();
            self.pos = end + 1;
            self.parse_dtd_decls(&subset, self.opts.base_uri.clone())?;
            self.skip_ws();
        }
        self.expect(">")?;
        if let Some(sys) = system {
            if self.opts.load_external {
                if let Some(text) = self.load_external(&sys, self.opts.base_uri.as_deref()) {
                    let base = self
                        .opts
                        .base_uri
                        .as_deref()
                        .and_then(|b| crate::uri::resolve(&sys, b));
                    // internal subset takes precedence: only add undeclared
                    let saved_entities = self.dtd.borrow().entities.clone();
                    let saved_att = self.dtd.borrow().attlists.clone();
                    self.parse_dtd_decls(&text, base)?;
                    let mut d = self.dtd.borrow_mut();
                    for (k, v) in saved_entities {
                        d.entities.insert(k, v);
                    }
                    for (k, v) in saved_att {
                        let list = d.attlists.entry(k).or_default();
                        for a in v {
                            list.retain(|x| x.name != a.name);
                            list.insert(0, a);
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn load_external(&self, sys: &str, base: Option<&str>) -> Option<String> {
        let abs = match base {
            Some(b) => crate::uri::resolve(sys, b).unwrap_or(sys.to_string()),
            None => sys.to_string(),
        };
        let path = crate::uri::to_file_path(&abs)?;
        let bytes = std::fs::read(path).ok()?;
        let t = decode_bytes(&bytes).ok()?;
        let t = normalize_newlines(&t).into_owned();
        // strip text declaration
        if t.starts_with("<?xml") {
            if let Some(e) = t.find("?>") {
                return Some(t[e + 2..].to_string());
            }
        }
        Some(t)
    }
    fn find_subset_end(&self) -> R<usize> {
        let b = self.s.as_bytes();
        let mut i = self.pos;
        while i < b.len() {
            match b[i] {
                b']' => return Ok(i),
                b'"' | b'\'' => {
                    let q = b[i];
                    i += 1;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                }
                b'<' if self.s[i..].starts_with("<!--") => {
                    i += self.s[i..].find("-->").ok_or("unterminated comment")? + 2;
                }
                _ => {}
            }
            i += 1;
        }
        Err("unterminated DOCTYPE internal subset".into())
    }
    fn parse_dtd_decls(&mut self, text: &str, base: Option<String>) -> R<()> {
        let mut q = DtdP { s: text, pos: 0 };
        loop {
            q.ws();
            if q.pos >= q.s.len() {
                break;
            }
            if q.eat("<!--") {
                let e = q.s[q.pos..]
                    .find("-->")
                    .ok_or("unterminated comment in DTD")?;
                q.pos += e + 3;
            } else if q.eat("<?") {
                let e = q.s[q.pos..].find("?>").ok_or("unterminated PI in DTD")?;
                q.pos += e + 2;
            } else if q.eat("<!ENTITY") {
                q.ws();
                let pe = q.eat("%");
                q.ws();
                let name = q.name()?;
                q.ws();
                let ent;
                if q.peek() == Some('"') || q.peek() == Some('\'') {
                    let v = q.quoted()?;
                    // expand parameter entities and char refs in entity value
                    let v = self.expand_entity_value(&v)?;
                    ent = Entity::Internal(v);
                } else {
                    let mut public = None;
                    let system;
                    if q.eat("SYSTEM") {
                        q.ws();
                        system = q.quoted()?;
                    } else if q.eat("PUBLIC") {
                        q.ws();
                        public = Some(q.quoted()?);
                        q.ws();
                        system = q.quoted()?;
                    } else {
                        return Err("bad entity declaration".into());
                    }
                    q.ws();
                    if q.eat("NDATA") {
                        q.ws();
                        let _n = q.name()?;
                        ent = Entity::Unparsed { system, public };
                    } else {
                        ent = Entity::External {
                            system,
                            base: base.clone(),
                        };
                    }
                }
                q.ws();
                q.expect(">")?;
                let mut d = self.dtd.borrow_mut();
                let map = if pe {
                    &mut d.pentities
                } else {
                    &mut d.entities
                };
                map.entry(name).or_insert(ent);
            } else if q.eat("<!ATTLIST") {
                q.ws();
                let ename = q.name()?;
                loop {
                    q.ws();
                    if q.eat(">") {
                        break;
                    }
                    let aname = q.name()?;
                    q.ws();
                    let atype;
                    if q.peek() == Some('(') {
                        let e = q.s[q.pos..].find(')').ok_or("bad enumeration")?;
                        q.pos += e + 1;
                        atype = "ENUM".to_string();
                    } else {
                        atype = q.name()?;
                        if atype == "NOTATION" {
                            q.ws();
                            let e = q.s[q.pos..].find(')').ok_or("bad notation")?;
                            q.pos += e + 1;
                        }
                    }
                    q.ws();
                    let mut default = None;
                    if q.eat("#REQUIRED") || q.eat("#IMPLIED") {
                    } else {
                        q.eat("#FIXED");
                        q.ws();
                        let v = q.quoted()?;
                        default = Some(v);
                    }
                    let mut d = self.dtd.borrow_mut();
                    let list = d.attlists.entry(ename.clone()).or_default();
                    if !list.iter().any(|a| a.name == aname) {
                        list.push(AttDef {
                            name: aname,
                            atype,
                            default,
                        });
                    }
                }
            } else if q.eat("<!") {
                // ELEMENT, NOTATION: skip to matching >
                let mut depth = 0;
                while let Some(c) = q.next() {
                    match c {
                        '"' | '\'' => {
                            let e = q.s[q.pos..].find(c).ok_or("unterminated literal")?;
                            q.pos += e + 1;
                        }
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        '>' if depth <= 0 => break,
                        _ => {}
                    }
                }
            } else if q.eat("%") {
                let name = q.name()?;
                q.expect(";")?;
                let ent = self.dtd.borrow().pentities.get(&name).cloned();
                match ent {
                    Some(Entity::Internal(v)) => {
                        self.parse_dtd_decls(&v, base.clone())?;
                    }
                    Some(Entity::External { system, base: eb }) => {
                        if self.opts.load_external {
                            if let Some(t) = self.load_external(&system, eb.as_deref()) {
                                let nb =
                                    eb.as_deref().and_then(|b| crate::uri::resolve(&system, b));
                                self.parse_dtd_decls(&t, nb)?;
                            }
                        }
                    }
                    _ => {}
                }
            } else if q.eat("<![") {
                // conditional section: INCLUDE/IGNORE (treat IGNORE by skipping)
                q.ws();
                let kw = if q.peek() == Some('%') {
                    q.next();
                    let n = q.name()?;
                    q.expect(";")?;
                    match self.dtd.borrow().pentities.get(&n) {
                        Some(Entity::Internal(v)) => v.trim().to_string(),
                        _ => "IGNORE".into(),
                    }
                } else {
                    q.name()?
                };
                q.ws();
                q.expect("[")?;
                let e = q.s[q.pos..]
                    .find("]]>")
                    .ok_or("unterminated conditional section")?;
                let body = q.s[q.pos..q.pos + e].to_string();
                q.pos += e + 3;
                if kw == "INCLUDE" {
                    self.parse_dtd_decls(&body, base.clone())?;
                }
            } else {
                return Err(format!(
                    "unexpected content in DTD near '{}'",
                    &q.s[q.pos..(q.pos + 20).min(q.s.len())]
                ));
            }
        }
        Ok(())
    }
    fn expand_entity_value(&self, v: &str) -> R<String> {
        let mut out = String::new();
        let mut rest = v;
        while let Some(i) = rest.find(['%', '&']) {
            out.push_str(&rest[..i]);
            let c = rest.as_bytes()[i];
            let after = &rest[i + 1..];
            let e = after
                .find(';')
                .ok_or("unterminated reference in entity value")?;
            let name = &after[..e];
            if c == b'%' {
                match self.dtd.borrow().pentities.get(name) {
                    Some(Entity::Internal(t)) => out.push_str(t),
                    _ => {}
                }
            } else if let Some(num) = name.strip_prefix('#') {
                let cp = if let Some(h) = num.strip_prefix('x') {
                    u32::from_str_radix(h, 16)
                } else {
                    num.parse::<u32>()
                }
                .map_err(|_| "bad character reference")?;
                let ch = char::from_u32(cp).ok_or("bad character reference")?;
                if !is_xml_char(ch, self.opts.xml11) {
                    return Err("character reference to illegal character".into());
                }
                out.push(ch);
            } else {
                // general entity refs are bypassed (kept)
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
            rest = &after[e + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }
    fn lookup_ns(&self, prefix: &str) -> Option<String> {
        if prefix == "xml" {
            return Some(XML_NS.to_string());
        }
        if prefix == "xmlns" {
            return None;
        }
        for (_, p, u) in self.ns.iter().rev() {
            if p == prefix {
                return if u.is_empty() { None } else { Some(u.clone()) };
            }
        }
        None
    }
    fn element(&mut self) -> R<()> {
        self.expect("<")?;
        let qname = self.name()?;
        let mut attrs: Vec<(String, String)> = Vec::new();
        loop {
            let ws = self.skip_ws();
            if self.eat("/>") {
                self.start_tag(&qname, attrs)?;
                self.end_tag();
                return Ok(());
            }
            if self.eat(">") {
                break;
            }
            if !ws {
                return Err("whitespace required between attributes".into());
            }
            let an = self.name()?;
            self.skip_ws();
            self.expect("=")?;
            self.skip_ws();
            let raw = self.quoted()?;
            if attrs.iter().any(|(n, _)| *n == an) {
                return Err(format!("duplicate attribute '{}'", an));
            }
            let v = self.attr_value(&raw)?;
            attrs.push((an, v));
        }
        self.start_tag(&qname, attrs)?;
        self.content(false)?;
        // end tag
        self.expect("</")?;
        let en = self.name()?;
        if en != qname {
            return Err(format!(
                "end tag '{}' does not match start tag '{}'",
                en, qname
            ));
        }
        self.skip_ws();
        self.expect(">")?;
        self.end_tag();
        Ok(())
    }
    fn attr_value(&mut self, raw: &str) -> R<String> {
        let mut out = String::with_capacity(raw.len());
        self.attr_value_into(raw, &mut out, 0)?;
        Ok(out)
    }
    fn attr_value_into(&mut self, raw: &str, out: &mut String, depth: usize) -> R<()> {
        if depth > 20 {
            return Err("entity recursion too deep".into());
        }
        let mut chars = raw.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            match c {
                '<' => return Err("'<' not allowed in attribute value".into()),
                '\t' | '\n' | '\r' => out.push(' '),
                '&' => {
                    let rest = &raw[i + 1..];
                    let e = rest.find(';').ok_or("unterminated entity reference")?;
                    let name = &rest[..e];
                    for _ in 0..=e {
                        chars.next();
                    }
                    if let Some(num) = name.strip_prefix('#') {
                        let cp = if let Some(h) = num.strip_prefix('x') {
                            u32::from_str_radix(h, 16)
                        } else {
                            num.parse::<u32>()
                        }
                        .map_err(|_| "bad character reference")?;
                        let ch = char::from_u32(cp).ok_or("bad character reference")?;
                        if !is_xml_char(ch, self.opts.xml11) {
                            return Err("character reference to illegal character".into());
                        }
                        out.push(ch);
                    } else {
                        match name {
                            "lt" => out.push('<'),
                            "gt" => out.push('>'),
                            "amp" => out.push('&'),
                            "apos" => out.push('\''),
                            "quot" => out.push('"'),
                            _ => {
                                let ent = self.dtd.borrow().entities.get(name).cloned();
                                match ent {
                                    Some(Entity::Internal(v)) => {
                                        if self.entity_stack.iter().any(|n| n == name) {
                                            return Err(format!("recursive entity '{}'", name));
                                        }
                                        self.entity_stack.push(name.to_string());
                                        // within entity replacement, literal < is an error, whitespace normalised
                                        self.attr_value_into(&v, out, depth + 1)?;
                                        self.entity_stack.pop();
                                    }
                                    Some(_) => {
                                        return Err(format!(
                                            "external entity '{}' in attribute value",
                                            name
                                        ))
                                    }
                                    None => return Err(format!("undeclared entity '{}'", name)),
                                }
                            }
                        }
                    }
                }
                c => {
                    if !is_xml_char(c, self.opts.xml11) {
                        return Err("illegal character in attribute".into());
                    }
                    out.push(c)
                }
            }
        }
        Ok(())
    }
    fn start_tag(&mut self, qname: &str, mut attrs: Vec<(String, String)>) -> R<()> {
        self.depth += 1;
        // default attributes from DTD
        let defs = self.dtd.borrow().attlists.get(qname).cloned();
        if let Some(defs) = &defs {
            for d in defs {
                if let Some(dv) = &d.default {
                    if !attrs.iter().any(|(n, _)| *n == d.name) {
                        let v = self.attr_value(dv)?;
                        attrs.push((d.name.clone(), v));
                    }
                }
            }
            for (n, v) in attrs.iter_mut() {
                if let Some(d) = defs.iter().find(|d| d.name == *n) {
                    if d.atype != "CDATA" {
                        *v = v
                            .split(' ')
                            .filter(|x| !x.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ");
                    }
                }
            }
        }
        let mut decls: Vec<(Rc<str>, Rc<str>)> = vec![];
        if self.opts.namespaces {
            for (n, v) in &attrs {
                if n == "xmlns" {
                    if v == XML_NS || v == XMLNS_NS {
                        return Err("reserved namespace cannot be default".into());
                    }
                    decls.push((Rc::from(""), Rc::from(v.as_str())));
                } else if let Some(p) = n.strip_prefix("xmlns:") {
                    if v.is_empty() && !self.opts.xml11 {
                        return Err(format!("cannot undeclare prefix '{}'", p));
                    }
                    if p == "xmlns" {
                        return Err("cannot declare xmlns prefix".into());
                    }
                    if (p == "xml") != (v == XML_NS) {
                        return Err("bad binding of xml prefix".into());
                    }
                    if v == XMLNS_NS {
                        return Err("cannot bind xmlns namespace".into());
                    }
                    if p == "xml" {
                        continue;
                    }
                    decls.push((Rc::from(p), Rc::from(v.as_str())));
                }
            }
            for (p, u) in &decls {
                self.ns.push((self.depth, p.to_string(), u.to_string()));
            }
        }
        let ename = self.resolve(qname, true)?;
        self.b.start_element(ename, decls);
        let mut seen: Vec<QName> = vec![];
        for (n, v) in attrs {
            if self.opts.namespaces && (n == "xmlns" || n.starts_with("xmlns:")) {
                continue;
            }
            let an = self.resolve(&n, false)?;
            if seen.contains(&an) {
                return Err(format!("duplicate attribute '{}'", n));
            }
            seen.push(an.clone());
            let atype = defs
                .as_ref()
                .and_then(|d| d.iter().find(|d| d.name == n))
                .map(|d| d.atype.clone());
            let is_xml_id = an.is(XML_NS, "id");
            let v = if is_xml_id {
                v.split(' ')
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                v
            };
            let idx = self.b.attribute(an, Rc::from(v)).map_err(|e| e.1)?;
            let is_id = is_xml_id || atype.as_deref() == Some("ID");
            let is_idrefs = matches!(atype.as_deref(), Some("IDREF") | Some("IDREFS"));
            self.b.set_attr_flags(idx, is_id, is_idrefs);
        }
        Ok(())
    }
    fn resolve(&self, qname: &str, is_elem: bool) -> R<QName> {
        if !self.opts.namespaces {
            return Ok(QName::local(qname));
        }
        match qname.find(':') {
            Some(i) => {
                let (p, l) = (&qname[..i], &qname[i + 1..]);
                if !is_ncname(p) || !is_ncname(l) {
                    return Err(format!("invalid QName '{}'", qname));
                }
                let u = self
                    .lookup_ns(p)
                    .ok_or_else(|| format!("unbound namespace prefix '{}'", p))?;
                Ok(QName::new(Some(p), Some(&u), l))
            }
            None => {
                if is_elem {
                    let u = self.lookup_ns("");
                    Ok(QName::new(None, u.as_deref(), qname))
                } else {
                    Ok(QName::local(qname))
                }
            }
        }
    }
    fn end_tag(&mut self) {
        self.b.end_element();
        let d = self.depth;
        while let Some((dd, _, _)) = self.ns.last() {
            if *dd >= d {
                self.ns.pop();
            } else {
                break;
            }
        }
        self.depth -= 1;
    }
    fn content(&mut self, top: bool) -> R<()> {
        let mut text = String::new();
        loop {
            let rest = &self.s[self.pos..];
            if rest.is_empty() {
                if top || self.in_external_entity {
                    break;
                }
                return Err("unexpected end of document".into());
            }
            // fast scan of text
            let stop = rest.find(['<', '&', ']']).unwrap_or(rest.len());
            if stop > 0 {
                let chunk = &rest[..stop];
                for c in chunk.chars() {
                    if !is_xml_char(c, self.opts.xml11) {
                        return Err(format!("illegal XML character U+{:04X}", c as u32));
                    }
                }
                text.push_str(chunk);
                self.pos += stop;
                continue;
            }
            if self.starts("]]>") {
                return Err("']]>' not allowed in content".into());
            }
            if self.eat("]") {
                text.push(']');
                continue;
            }
            if self.starts("</") {
                if top && !self.in_external_entity {
                    return Err("unexpected end tag".into());
                }
                break;
            }
            if self.starts("<![CDATA[") {
                self.pos += 9;
                let e = self.s[self.pos..]
                    .find("]]>")
                    .ok_or("unterminated CDATA section")?;
                text.push_str(&self.s[self.pos..self.pos + e]);
                self.pos += e + 3;
                continue;
            }
            if self.starts("&") {
                self.pos += 1;
                let e = self.s[self.pos..]
                    .find(';')
                    .ok_or("unterminated entity reference")?;
                let name = self.s[self.pos..self.pos + e].to_string();
                self.pos += e + 1;
                if let Some(num) = name.strip_prefix('#') {
                    let cp = if let Some(h) = num.strip_prefix('x') {
                        u32::from_str_radix(h, 16)
                    } else {
                        num.parse::<u32>()
                    }
                    .map_err(|_| "bad character reference")?;
                    let ch = char::from_u32(cp).ok_or("bad character reference")?;
                    if !is_xml_char(ch, self.opts.xml11) {
                        return Err("character reference to illegal character".into());
                    }
                    text.push(ch);
                    continue;
                }
                match name.as_str() {
                    "lt" => text.push('<'),
                    "gt" => text.push('>'),
                    "amp" => text.push('&'),
                    "apos" => text.push('\''),
                    "quot" => text.push('"'),
                    _ => {
                        let ent = self.dtd.borrow().entities.get(&name).cloned();
                        let repl = match ent {
                            Some(Entity::Internal(v)) => v,
                            Some(Entity::External { system, base }) => {
                                if !self.opts.load_external {
                                    continue;
                                }
                                match self.load_external(&system, base.as_deref()) {
                                    Some(t) => t,
                                    None => {
                                        return Err(format!(
                                            "cannot load external entity '{}'",
                                            name
                                        ))
                                    }
                                }
                            }
                            Some(Entity::Unparsed { .. }) => {
                                return Err(format!("reference to unparsed entity '{}'", name))
                            }
                            None => return Err(format!("undeclared entity '{}'", name)),
                        };
                        if self.entity_stack.iter().any(|n| *n == name) {
                            return Err(format!("recursive entity '{}'", name));
                        }
                        self.expansion += repl.len();
                        if self.expansion > 50_000_000 {
                            return Err("entity expansion limit exceeded".into());
                        }
                        if !repl.contains('<') && !repl.contains('&') {
                            text.push_str(&repl);
                        } else {
                            self.flush_text(&mut text);
                            let mut sub = P {
                                s: &repl,
                                pos: 0,
                                opts: self.opts,
                                dtd: self.dtd.clone(),
                                b: &mut *self.b,
                                ns: std::mem::take(&mut self.ns),
                                depth: self.depth,
                                expansion: self.expansion,
                                entity_stack: std::mem::take(&mut self.entity_stack),
                                in_external_entity: true,
                            };
                            sub.entity_stack.push(name.clone());
                            let r = sub.content(false);
                            let at_end = sub.pos >= sub.s.len();
                            sub.entity_stack.pop();
                            self.ns = std::mem::take(&mut sub.ns);
                            self.entity_stack = std::mem::take(&mut sub.entity_stack);
                            self.expansion = sub.expansion;
                            r?;
                            if !at_end {
                                return Err("entity replacement text is not well-balanced".into());
                            }
                        }
                    }
                }
                continue;
            }
            // markup
            self.flush_text(&mut text);
            if self.starts("<!--") {
                self.comment()?;
            } else if self.starts("<?") {
                self.pi()?;
            } else if self.starts("<!") {
                return Err("unexpected markup declaration".into());
            } else {
                self.element()?;
            }
        }
        self.flush_text(&mut text);
        Ok(())
    }
    fn flush_text(&mut self, text: &mut String) {
        if text.is_empty() {
            return;
        }
        if self.opts.strip_whitespace && text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
        {
            text.clear();
            return;
        }
        self.b.text(text);
        text.clear();
    }
}

struct DtdP<'a> {
    s: &'a str,
    pos: usize,
}
impl<'a> DtdP<'a> {
    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }
    fn peek(&self) -> Option<char> {
        self.s[self.pos..].chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.s[self.pos..].starts_with(t) {
            self.pos += t.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &str) -> R<()> {
        if self.eat(t) {
            Ok(())
        } else {
            Err(format!("expected '{}' in DTD", t))
        }
    }
    fn name(&mut self) -> R<String> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_name_char(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err("expected name in DTD".into());
        }
        Ok(self.s[start..self.pos].to_string())
    }
    fn quoted(&mut self) -> R<String> {
        let q = self.next().ok_or("unexpected end of DTD")?;
        if q != '"' && q != '\'' {
            return Err("expected literal in DTD".into());
        }
        let e = self.s[self.pos..]
            .find(q)
            .ok_or("unterminated literal in DTD")?;
        let v = self.s[self.pos..self.pos + e].to_string();
        self.pos += e + 1;
        Ok(v)
    }
}

/// Parse a string into a document using default (namespace-aware) options.
pub fn parse_str(text: &str) -> Result<Rc<Document>, ParseError> {
    parse_document(
        text,
        &ParseOptions {
            namespaces: true,
            ..Default::default()
        },
    )
}
