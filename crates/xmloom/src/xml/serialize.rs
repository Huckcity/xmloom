//! XSLT and XQuery Serialization 3.1: xml, html, xhtml, text, json and adaptive methods.

use super::tree::*;
use crate::error::*;
use crate::xdm::atomic::Atomic;
use crate::xdm::item::*;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum Method {
    Xml,
    Html,
    Xhtml,
    Text,
    Json,
    Adaptive,
}

#[derive(Clone, Debug)]
pub struct SerParams {
    pub method: Method,
    pub indent: bool,
    pub omit_xml_declaration: bool,
    pub standalone: Option<String>,
    pub doctype_public: Option<String>,
    pub doctype_system: Option<String>,
    pub encoding: String,
    pub cdata_section_elements: Vec<QName>,
    pub character_map: HashMap<char, String>,
    pub item_separator: Option<String>,
    pub html_version: f64,
    pub include_content_type: bool,
    pub escape_uri_attributes: bool,
    pub undeclare_prefixes: bool,
    pub normalization_form: Option<String>,
    pub byte_order_mark: bool,
    pub media_type: Option<String>,
    pub json_node_output_method: Method,
    pub allow_duplicate_names: bool,
    pub suppress_indentation: Vec<QName>,
    pub version: String,
    pub indent_spaces: usize,
    /// method was given explicitly (otherwise chosen from the result's root element)
    pub method_explicit: bool,
}

impl Default for SerParams {
    fn default() -> Self {
        SerParams {
            method: Method::Xml,
            indent: false,
            omit_xml_declaration: false,
            standalone: None,
            doctype_public: None,
            doctype_system: None,
            encoding: "UTF-8".into(),
            cdata_section_elements: vec![],
            character_map: HashMap::new(),
            item_separator: None,
            html_version: 5.0,
            include_content_type: true,
            escape_uri_attributes: true,
            undeclare_prefixes: false,
            normalization_form: None,
            byte_order_mark: false,
            media_type: None,
            json_node_output_method: Method::Xml,
            allow_duplicate_names: false,
            suppress_indentation: vec![],
            version: "1.0".into(),
            indent_spaces: 3,
            method_explicit: false,
        }
    }
}

pub fn method_from_str(s: &str) -> Option<Method> {
    Some(match s.trim() {
        "xml" => Method::Xml,
        "html" => Method::Html,
        "xhtml" => Method::Xhtml,
        "text" => Method::Text,
        "json" => Method::Json,
        "adaptive" => Method::Adaptive,
        _ => return None,
    })
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track", "wbr", "basefont", "frame", "isindex", "command",
];
const BOOL_ATTRS: &[&str] = &[
    "checked", "compact", "declare", "defer", "disabled", "ismap", "multiple", "nohref",
    "noresize", "noshade", "nowrap", "readonly", "selected",
];
const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

pub struct Serializer<'a> {
    p: &'a SerParams,
    out: String,
    ns_stack: Vec<Vec<(Rc<str>, Rc<str>)>>,
    depth: usize,
    wrote_decl: bool,
    wrote_doctype: bool,
    first_element: bool,
}

/// Serialize a sequence (sequence normalization applied) to a string.
pub fn serialize(items: &[Item], p: &SerParams) -> XResult<String> {
    match p.method {
        Method::Json => {
            let mut s = String::new();
            if items.len() > 1 {
                return Err(XError::new(
                    "SERE0023",
                    "JSON serialization of a sequence of more than one item",
                ));
            }
            match items.first() {
                None => s.push_str("null"),
                Some(i) => json_item(i, p, &mut s, 0)?,
            }
            return Ok(apply_normalization(s, p));
        }
        Method::Adaptive => {
            let sep = p.item_separator.clone().unwrap_or_else(|| "\n".into());
            let mut parts = vec![];
            for i in items {
                let mut s = String::new();
                adaptive_item(i, p, &mut s)?;
                parts.push(s);
            }
            return Ok(parts.join(&sep));
        }
        _ => {}
    }
    let doc = normalize_sequence(items, p)?;
    let mut s = Serializer {
        p,
        out: String::new(),
        ns_stack: vec![vec![]],
        depth: 0,
        wrote_decl: false,
        wrote_doctype: false,
        first_element: true,
    };
    if (p.standalone.is_some() || p.doctype_system.is_some())
        && matches!(p.method, Method::Xml | Method::Xhtml)
    {
        let root = doc.root();
        let elems = root
            .children()
            .filter(|c| c.kind() == NodeKind::Element)
            .count();
        let text = root
            .children()
            .any(|c| c.kind() == NodeKind::Text && !c.value().trim().is_empty());
        if elems != 1 || text {
            return Err(XError::new("SEPM0004", "standalone or doctype-system requires a well-formed document with a single element"));
        }
    }
    s.write_document(&doc.root())?;
    let mut out = apply_normalization(s.out, p);
    if p.byte_order_mark {
        out.insert(0, '\u{FEFF}');
    }
    Ok(out)
}

fn apply_normalization(s: String, p: &SerParams) -> String {
    use unicode_normalization::UnicodeNormalization;
    match p.normalization_form.as_deref() {
        Some("NFC") => s.nfc().collect(),
        Some("NFD") => s.nfd().collect(),
        Some("NFKC") => s.nfkc().collect(),
        Some("NFKD") => s.nfkd().collect(),
        _ => s,
    }
}

/// Sequence normalization (Serialization 3.1 §2)
pub fn normalize_sequence(items: &[Item], p: &SerParams) -> XResult<Rc<Document>> {
    let mut b = TreeBuilder::new();
    b.start_document();
    let sep = p.item_separator.clone();
    let mut prev_atomic = false;
    let mut first = true;
    for it in items {
        if let Some(s) = &sep {
            if !first {
                b.text(s);
            }
        }
        first = false;
        match it {
            Item::Atomic(a) => {
                if prev_atomic && sep.is_none() {
                    b.text(" ");
                }
                b.text(&a.to_str());
                prev_atomic = true;
            }
            Item::Node(n) => {
                prev_atomic = false;
                match n.kind() {
                    NodeKind::Attribute | NodeKind::Namespace => {
                        return Err(XError::new(
                            "SENR0001",
                            "Cannot serialize a free-standing attribute or namespace node",
                        ));
                    }
                    NodeKind::Document => {
                        for c in n.children() {
                            b.copy_node(&c, true).map_err(|e| XError::new(e.0, e.1))?;
                        }
                    }
                    _ => b.copy_node(n, true).map_err(|e| XError::new(e.0, e.1))?,
                }
            }
            Item::Array(a) => {
                // arrays are flattened
                let mut flat = vec![];
                for m in &a.members {
                    flat.extend(m.iter().cloned());
                }
                let d = normalize_sequence(&flat, p)?;
                for c in d.root().children() {
                    b.copy_node(&c, true).map_err(|e| XError::new(e.0, e.1))?;
                }
                prev_atomic = false;
            }
            Item::Map(_) | Item::Function(_) => {
                return Err(XError::new(
                    "SENR0001",
                    "Cannot serialize a map or function item with this output method",
                ));
            }
        }
    }
    b.end_document();
    Ok(b.finish())
}

fn is_html_like(p: &SerParams) -> bool {
    p.method == Method::Html
}

impl<'a> Serializer<'a> {
    fn write_document(&mut self, d: &NodeRef) -> XResult<()> {
        if self.p.method == Method::Text {
            let s = d.string_value();
            self.out.push_str(&self.map_chars_text(&s));
            return Ok(());
        }
        let has_element = d.children().any(|c| c.kind() == NodeKind::Element);
        if self.p.method == Method::Xml || self.p.method == Method::Xhtml {
            let omit = self.p.omit_xml_declaration && self.p.standalone.is_none();
            if !omit {
                let mut decl = format!(
                    "<?xml version=\"{}\" encoding=\"{}\"",
                    self.p.version, self.p.encoding
                );
                if let Some(sa) = &self.p.standalone {
                    if sa != "omit" {
                        decl.push_str(&format!(" standalone=\"{}\"", sa));
                    }
                }
                decl.push_str("?>");
                self.out.push_str(&decl);
                self.wrote_decl = true;
                if self.p.indent || true {
                    // Saxon writes a newline after the declaration only when indenting
                    if self.p.indent {
                        self.out.push('\n');
                    }
                }
            }
        }
        let _ = has_element;
        let children: Vec<NodeRef> = d.children().collect();
        for (i, c) in children.iter().enumerate() {
            if self.p.indent
                && i > 0
                && c.kind() != NodeKind::Text
                && children[i - 1].kind() != NodeKind::Text
            {
                self.out.push('\n');
            }
            self.write_node(c, false)?;
        }
        Ok(())
    }

    fn write_doctype(&mut self, root_name: &str) {
        if self.wrote_doctype {
            return;
        }
        self.wrote_doctype = true;
        let p = self.p;
        match (&p.doctype_public, &p.doctype_system) {
            (Some(pubid), Some(sys)) => self.out.push_str(&format!(
                "<!DOCTYPE {} PUBLIC \"{}\" \"{}\">",
                root_name, pubid, sys
            )),
            (None, Some(sys)) => self
                .out
                .push_str(&format!("<!DOCTYPE {} SYSTEM \"{}\">", root_name, sys)),
            (Some(pubid), None) if p.method == Method::Html => self
                .out
                .push_str(&format!("<!DOCTYPE {} PUBLIC \"{}\">", root_name, pubid)),
            _ => {
                if (p.method == Method::Html || p.method == Method::Xhtml)
                    && p.html_version >= 5.0
                    && root_name.eq_ignore_ascii_case("html")
                {
                    let local = root_name.rsplit(':').next().unwrap_or("html");
                    let dn = if p.method == Method::Html {
                        local
                    } else {
                        "html"
                    };
                    self.out.push_str(&format!("<!DOCTYPE {}>", dn));
                } else {
                    return;
                }
            }
        }
        self.out.push('\n');
    }

    fn lookup(&self, prefix: &str) -> Option<Rc<str>> {
        for scope in self.ns_stack.iter().rev() {
            for (p, u) in scope.iter().rev() {
                if &**p == prefix {
                    return Some(u.clone());
                }
            }
        }
        if prefix.is_empty() {
            return Some(Rc::from(""));
        }
        None
    }

    fn write_node(&mut self, n: &NodeRef, in_raw: bool) -> XResult<()> {
        match n.kind() {
            NodeKind::Element => self.write_element(n),
            NodeKind::Text => {
                let v = n.value();
                if in_raw {
                    self.out.push_str(&v);
                } else {
                    let esc = self.escape_text(&v);
                    self.out.push_str(&esc);
                }
                Ok(())
            }
            NodeKind::Comment => {
                self.out.push_str("<!--");
                self.out.push_str(&n.value());
                self.out.push_str("-->");
                Ok(())
            }
            NodeKind::PI => {
                self.out.push_str("<?");
                self.out.push_str(&n.local_name());
                let v = n.value();
                if !v.is_empty() {
                    self.out.push(' ');
                    self.out.push_str(&v);
                }
                if is_html_like(self.p) {
                    self.out.push('>');
                } else {
                    self.out.push_str("?>");
                }
                Ok(())
            }
            NodeKind::Document => {
                for c in n.children() {
                    self.write_node(&c, in_raw)?;
                }
                Ok(())
            }
            _ => Err(XError::new(
                "SENR0001",
                "Cannot serialize attribute or namespace node",
            )),
        }
    }

    fn write_element(&mut self, n: &NodeRef) -> XResult<()> {
        let name = n.name().unwrap();
        let html = is_html_like(self.p) && name.ns.is_none();
        let xhtml_elem = self.p.method == Method::Xhtml
            || (self.p.method == Method::Html && name.ns_str() == XHTML_NS);
        if self.first_element {
            self.first_element = false;
            if self.p.method != Method::Text {
                let has_dt = self.p.doctype_system.is_some()
                    || (self.p.method == Method::Html && self.p.doctype_public.is_some());
                let html5 = (self.p.method == Method::Html || self.p.method == Method::Xhtml)
                    && self.p.html_version >= 5.0
                    && name.local.eq_ignore_ascii_case("html");
                if has_dt || html5 {
                    if !self.out.is_empty() && !self.out.ends_with('\n') {
                        self.out.push('\n');
                    }
                    self.write_doctype(&name.lexical());
                }
            }
        }
        self.out.push('<');
        self.out.push_str(&name.lexical());
        // namespace declarations
        let mut scope: Vec<(Rc<str>, Rc<str>)> = vec![];
        let mut needed: Vec<(Rc<str>, Rc<str>)> = vec![];
        for (p, u) in &n.data().ns_decls {
            needed.push((p.clone(), u.clone()));
        }
        let ep: Rc<str> = name.prefix.clone().unwrap_or_else(|| Rc::from(""));
        let eu: Rc<str> = name.ns.clone().unwrap_or_else(|| Rc::from(""));
        if !needed.iter().any(|(p, _)| *p == ep) {
            needed.insert(0, (ep.clone(), eu.clone()));
        } else {
            // the element's own binding must win
            for x in needed.iter_mut() {
                if x.0 == ep {
                    x.1 = eu.clone();
                }
            }
        }
        for a in n.attributes() {
            let an = a.name().unwrap();
            if let (Some(p), Some(u)) = (&an.prefix, &an.ns) {
                if &**p != "xml" && !needed.iter().any(|(pp, _)| pp == p) {
                    needed.push((p.clone(), u.clone()));
                }
            }
        }
        for (p, u) in needed {
            if &*p == "xml" {
                continue;
            }
            let cur = self.lookup(&p);
            if cur.as_deref() == Some(&*u) {
                continue;
            }
            if u.is_empty() && !p.is_empty() {
                // prefix undeclaration only in XML 1.1 with undeclare-prefixes
                if !(self.p.undeclare_prefixes && self.p.version == "1.1") {
                    continue;
                }
            }
            if u.is_empty() && p.is_empty() && cur.as_deref().map(|c| c.is_empty()).unwrap_or(true)
            {
                continue;
            }
            if html && p.is_empty() && u.is_empty() {
                continue;
            }
            if p.is_empty() {
                self.out.push_str(" xmlns=\"");
            } else {
                self.out.push_str(" xmlns:");
                self.out.push_str(&p);
                self.out.push_str("=\"");
            }
            self.out.push_str(&self.escape_attr(&u, false));
            self.out.push('"');
            scope.push((p, u));
        }
        self.ns_stack.push(scope);
        for a in n.attributes() {
            let an = a.name().unwrap();
            let v = a.value();
            if html
                && BOOL_ATTRS.contains(&an.local.to_ascii_lowercase().as_str())
                && an.ns.is_none()
                && v.eq_ignore_ascii_case(&an.local)
                && self.p.method == Method::Html
            {
                self.out.push(' ');
                self.out.push_str(&an.lexical());
                continue;
            }
            self.out.push(' ');
            self.out.push_str(&an.lexical());
            self.out.push_str("=\"");
            let is_uri = (html || xhtml_elem)
                && self.p.escape_uri_attributes
                && is_uri_attr(&name.local, &an.local);
            let val = if is_uri {
                use unicode_normalization::UnicodeNormalization;
                let nfc: String = v.nfc().collect();
                crate::uri::escape_html_uri(&nfc)
            } else {
                v.to_string()
            };
            let esc = self.escape_attr(&val, html);
            self.out.push_str(&esc);
            self.out.push('"');
        }
        let children: Vec<NodeRef> = n.children().collect();
        let lname = name.local.to_ascii_lowercase();
        // html meta content-type insertion
        let insert_meta = (html || (xhtml_elem && self.p.method != Method::Xml))
            && lname == "head"
            && self.p.include_content_type;
        if children.is_empty() && !insert_meta {
            if html {
                self.out.push('>');
                if !VOID.contains(&lname.as_str()) {
                    self.out.push_str(&format!("</{}>", name.lexical()));
                }
            } else if xhtml_elem && (name.ns_str() == XHTML_NS || self.p.method == Method::Xhtml) {
                let html_el =
                    name.ns_str() == XHTML_NS || (name.ns.is_none() && self.p.html_version >= 5.0);
                if VOID.contains(&lname.as_str()) && html_el {
                    self.out.push_str(" />");
                } else {
                    self.out.push_str(&format!("></{}>", name.lexical()));
                }
            } else {
                self.out.push_str("/>");
            }
            self.ns_stack.pop();
            return Ok(());
        }
        self.out.push('>');
        if insert_meta {
            let mt = self
                .p
                .media_type
                .clone()
                .unwrap_or_else(|| "text/html".into());
            if self.p.indent {
                self.newline_indent(self.depth + 1);
            }
            let close = if html { ">" } else { " />" };
            self.out.push_str(&format!(
                "<meta http-equiv=\"Content-Type\" content=\"{}; charset={}\"{}",
                mt, self.p.encoding, close
            ));
        }
        let raw = html && (lname == "script" || lname == "style");
        let cdata = self.p.cdata_section_elements.contains(&name);
        let indent_children = self.p.indent
            && !children
                .iter()
                .any(|c| c.kind() == NodeKind::Text && !c.value().trim().is_empty())
            && !self.p.suppress_indentation.contains(&name)
            && !(html && (lname == "pre" || lname == "textarea" || raw));
        self.depth += 1;
        for c in &children {
            if insert_meta
                && c.kind() == NodeKind::Element
                && c.local_name().eq_ignore_ascii_case("meta")
                && c.attributes().any(|a| {
                    a.local_name().eq_ignore_ascii_case("http-equiv")
                        && a.value().trim().eq_ignore_ascii_case("content-type")
                })
            {
                continue;
            }
            if indent_children && !(c.kind() == NodeKind::Text) {
                self.newline_indent(self.depth);
            }
            if indent_children && c.kind() == NodeKind::Text && c.value().trim().is_empty() {
                continue;
            }
            if cdata && c.kind() == NodeKind::Text {
                let v = c.value();
                self.out.push_str("<![CDATA[");
                self.out.push_str(&v.replace("]]>", "]]]]><![CDATA[>"));
                self.out.push_str("]]>");
                continue;
            }
            self.write_node(c, raw)?;
        }
        self.depth -= 1;
        if indent_children && children.iter().any(|c| c.kind() != NodeKind::Text) {
            self.newline_indent(self.depth);
        }
        self.out.push_str("</");
        self.out.push_str(&name.lexical());
        self.out.push('>');
        self.ns_stack.pop();
        Ok(())
    }

    fn newline_indent(&mut self, depth: usize) {
        self.out.push('\n');
        for _ in 0..depth * self.p.indent_spaces {
            self.out.push(' ');
        }
    }

    fn map_chars_text(&self, s: &str) -> String {
        if self.p.character_map.is_empty() {
            return s.to_string();
        }
        let mut out = String::new();
        for c in s.chars() {
            match self.p.character_map.get(&c) {
                Some(r) => out.push_str(r),
                None => out.push(c),
            }
        }
        out
    }

    fn escape_text(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let html = is_html_like(self.p);
        let ascii = self.p.encoding.eq_ignore_ascii_case("us-ascii")
            || self.p.encoding.eq_ignore_ascii_case("ascii");
        let latin1 = self.p.encoding.eq_ignore_ascii_case("iso-8859-1");
        for c in s.chars() {
            if let Some(r) = self.p.character_map.get(&c) {
                out.push_str(r);
                continue;
            }
            match c {
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '&' => out.push_str("&amp;"),
                '\r' => out.push_str("&#xD;"),
                '\u{7F}'..='\u{9F}' if !html => out.push_str(&format!("&#x{:X};", c as u32)),
                '\u{2028}' => out.push_str("&#x2028;"),
                c if (ascii && c as u32 > 127) || (latin1 && c as u32 > 255) => {
                    out.push_str(&format!("&#{};", c as u32))
                }
                c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {
                    out.push_str(&format!("&#x{:X};", c as u32))
                }
                c => out.push(c),
            }
        }
        out
    }

    fn escape_attr(&self, s: &str, html: bool) -> String {
        let mut out = String::with_capacity(s.len());
        let chars: Vec<char> = s.chars().collect();
        let ascii = self.p.encoding.eq_ignore_ascii_case("us-ascii");
        for (i, &c) in chars.iter().enumerate() {
            if let Some(r) = self.p.character_map.get(&c) {
                out.push_str(r);
                continue;
            }
            match c {
                '<' if !html => out.push_str("&lt;"),
                '>' if !html => out.push_str("&gt;"),
                '&' => {
                    if html && chars.get(i + 1) == Some(&'{') {
                        out.push('&');
                    } else {
                        out.push_str("&amp;");
                    }
                }
                '"' => out.push_str("&quot;"),
                '\n' => out.push_str("&#xA;"),
                '\r' => out.push_str("&#xD;"),
                '\t' => out.push_str("&#x9;"),
                c if ascii && c as u32 > 127 => out.push_str(&format!("&#{};", c as u32)),
                c if (c as u32) < 0x20 => out.push_str(&format!("&#x{:X};", c as u32)),
                '\u{7F}'..='\u{9F}' | '\u{2028}' if !html => {
                    out.push_str(&format!("&#x{:X};", c as u32))
                }
                c => out.push(c),
            }
        }
        out
    }
}

fn is_uri_attr(elem: &str, attr: &str) -> bool {
    let e = elem.to_ascii_lowercase();
    let a = attr.to_ascii_lowercase();
    matches!(
        (e.as_str(), a.as_str()),
        ("a", "href")
            | ("a", "name")
            | ("area", "href")
            | ("base", "href")
            | ("blockquote", "cite")
            | ("del", "cite")
            | ("form", "action")
            | ("frame", "src")
            | ("frame", "longdesc")
            | ("head", "profile")
            | ("iframe", "src")
            | ("iframe", "longdesc")
            | ("img", "src")
            | ("img", "longdesc")
            | ("img", "usemap")
            | ("input", "src")
            | ("input", "usemap")
            | ("ins", "cite")
            | ("link", "href")
            | ("object", "classid")
            | ("object", "codebase")
            | ("object", "data")
            | ("object", "usemap")
            | ("q", "cite")
            | ("script", "src")
    )
}

// ---------------- JSON ----------------

pub fn json_escape(s: &str, out: &mut String, p: &SerParams) {
    out.push('"');
    for c in s.chars() {
        if let Some(r) = p.character_map.get(&c) {
            out.push_str(r);
            continue;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '/' => out.push_str("\\/"),
            c if (c as u32) < 0x20 || (0x7F..=0x9F).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{:04X}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn json_item(i: &Item, p: &SerParams, out: &mut String, depth: usize) -> XResult<()> {
    match i {
        Item::Atomic(a) => match a {
            Atomic::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
            Atomic::Integer(..) | Atomic::Decimal(_) | Atomic::Float(_) | Atomic::Double(_) => {
                let f = a.to_f64();
                if f.is_nan() || f.is_infinite() {
                    return Err(XError::new(
                        "SERE0020",
                        "NaN or INF cannot be serialized as JSON",
                    ));
                }
                out.push_str(&a.to_str());
            }
            _ => json_escape(&a.to_str(), out, p),
        },
        Item::Node(n) => {
            let mut np = p.clone();
            np.method = p.json_node_output_method.clone();
            np.omit_xml_declaration = true;
            let s = serialize(&[Item::Node(n.clone())], &np)?;
            json_escape(&s, out, p);
        }
        Item::Map(m) => {
            out.push('{');
            let mut seen = std::collections::HashSet::new();
            for (k, (key, v)) in m.entries.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                if p.indent {
                    out.push('\n');
                    out.push_str(&"  ".repeat(depth + 1));
                }
                let ks = key.to_str();
                if !seen.insert(ks.to_string()) && !p.allow_duplicate_names {
                    return Err(XError::new(
                        "SERE0022",
                        format!("Duplicate key '{}' in JSON output", ks),
                    ));
                }
                json_escape(&ks, out, p);
                out.push(':');
                json_value(v, p, out, depth + 1)?;
            }
            if p.indent && !m.entries.is_empty() {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
            }
            out.push('}');
        }
        Item::Array(a) => {
            out.push('[');
            for (k, v) in a.members.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                json_value(v, p, out, depth + 1)?;
            }
            out.push(']');
        }
        Item::Function(_) => {
            return Err(XError::new(
                "SERE0021",
                "Function items cannot be serialized as JSON",
            ))
        }
    }
    Ok(())
}

fn json_value(v: &[Item], p: &SerParams, out: &mut String, depth: usize) -> XResult<()> {
    match v.len() {
        0 => out.push_str("null"),
        1 => json_item(&v[0], p, out, depth)?,
        _ => {
            return Err(XError::new(
                "SERE0023",
                "JSON serialization of a sequence of more than one item",
            ))
        }
    }
    Ok(())
}

// ---------------- adaptive ----------------

fn adaptive_item(i: &Item, p: &SerParams, out: &mut String) -> XResult<()> {
    match i {
        Item::Atomic(a) => match a {
            Atomic::String(s, _) | Atomic::Untyped(s) | Atomic::AnyURI(s) => {
                out.push('"');
                for c in s.chars() {
                    if c == '"' {
                        out.push_str("\"\"");
                    } else {
                        out.push(c);
                    }
                }
                out.push('"');
            }
            Atomic::Boolean(b) => out.push_str(if *b { "true()" } else { "false()" }),
            Atomic::Integer(..) | Atomic::Decimal(_) => out.push_str(&a.to_str()),
            Atomic::Double(d) => {
                if d.is_nan() {
                    out.push_str("NaN");
                } else if d.is_infinite() {
                    out.push_str(if *d > 0.0 { "INF" } else { "-INF" });
                } else {
                    let s = format!("{:e}", d);
                    let (m, e) = s.split_once('e').unwrap();
                    let m = if m.contains('.') {
                        m.to_string()
                    } else {
                        format!("{}.0", m)
                    };
                    out.push_str(&format!("{}e{}", m, e));
                }
            }
            Atomic::QName(q) => out.push_str(&format!("Q{{{}}}{}", q.ns_str(), q.local)),
            _ => out.push_str(&format!(
                "xs:{}(\"{}\")",
                a.type_of().primitive().local_name(),
                a.to_str()
            )),
        },
        Item::Node(n) => {
            if n.kind() == NodeKind::Attribute {
                out.push_str(&format!(
                    "{}=\"{}\"",
                    n.name().unwrap().lexical(),
                    n.value()
                ));
            } else if n.kind() == NodeKind::Namespace {
                let pfx = n.local_name();
                out.push_str(&format!(
                    "xmlns{}=\"{}\"",
                    if pfx.is_empty() {
                        String::new()
                    } else {
                        format!(":{}", pfx)
                    },
                    n.value()
                ));
            } else {
                let mut np = p.clone();
                np.method = Method::Xml;
                np.omit_xml_declaration = true;
                np.item_separator = None;
                out.push_str(&serialize(std::slice::from_ref(i), &np)?);
            }
        }
        Item::Map(m) => {
            out.push_str("map{");
            for (k, (key, v)) in m.entries.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                adaptive_item(&Item::Atomic(key.clone()), p, out)?;
                out.push(':');
                adaptive_seq(v, p, out)?;
            }
            out.push('}');
        }
        Item::Array(a) => {
            out.push('[');
            for (k, v) in a.members.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                adaptive_seq(v, p, out)?;
            }
            out.push(']');
        }
        Item::Function(f) => match &f.name {
            Some(n) => out.push_str(&format!("Q{{{}}}{}#{}", n.ns_str(), n.local, f.arity)),
            None => out.push_str(&format!("(anonymous-function)#{}", f.arity)),
        },
    }
    Ok(())
}

fn adaptive_seq(v: &[Item], p: &SerParams, out: &mut String) -> XResult<()> {
    if v.len() == 1 {
        return adaptive_item(&v[0], p, out);
    }
    out.push('(');
    for (k, i) in v.iter().enumerate() {
        if k > 0 {
            out.push(',');
        }
        adaptive_item(i, p, out)?;
    }
    out.push(')');
    Ok(())
}

/// Serialize a node tree as XML without declaration (convenience).
pub fn to_xml_string(n: &NodeRef) -> String {
    let p = SerParams {
        omit_xml_declaration: true,
        ..Default::default()
    };
    serialize(&[Item::Node(n.clone())], &p).unwrap_or_default()
}
