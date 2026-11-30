//! Arena-based XDM node tree. Nodes are stored in document order, so the
//! arena index doubles as the document-order key within one document.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const NONE: u32 = u32::MAX;

pub const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum NodeKind {
    Document,
    Element,
    Attribute,
    Text,
    Comment,
    PI,
    Namespace,
}

/// An expanded QName. Equality and hashing ignore the prefix.
#[derive(Clone)]
pub struct QName {
    pub prefix: Option<Rc<str>>,
    pub ns: Option<Rc<str>>,
    pub local: Rc<str>,
}

impl QName {
    pub fn local(l: &str) -> QName {
        QName {
            prefix: None,
            ns: None,
            local: l.into(),
        }
    }
    pub fn new(prefix: Option<&str>, ns: Option<&str>, local: &str) -> QName {
        QName {
            prefix: prefix.filter(|p| !p.is_empty()).map(Rc::from),
            ns: ns.filter(|n| !n.is_empty()).map(Rc::from),
            local: Rc::from(local),
        }
    }
    pub fn ns_str(&self) -> &str {
        self.ns.as_deref().unwrap_or("")
    }
    pub fn prefix_str(&self) -> &str {
        self.prefix.as_deref().unwrap_or("")
    }
    pub fn is(&self, ns: &str, local: &str) -> bool {
        &*self.local == local && self.ns_str() == ns
    }
    /// Lexical form prefix:local
    pub fn lexical(&self) -> String {
        match &self.prefix {
            Some(p) if !p.is_empty() => format!("{}:{}", p, self.local),
            _ => self.local.to_string(),
        }
    }
    /// Q{uri}local form
    pub fn eqname(&self) -> String {
        format!("Q{{{}}}{}", self.ns_str(), self.local)
    }
    pub fn with_prefix(&self, p: Option<Rc<str>>) -> QName {
        QName {
            prefix: p,
            ns: self.ns.clone(),
            local: self.local.clone(),
        }
    }
}

impl PartialEq for QName {
    fn eq(&self, o: &QName) -> bool {
        self.local == o.local && self.ns_str() == o.ns_str()
    }
}
impl Eq for QName {}
impl Hash for QName {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.local.hash(h);
        self.ns_str().hash(h);
    }
}
impl fmt::Debug for QName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.ns.is_some() {
            write!(f, "{}", self.eqname())
        } else {
            write!(f, "{}", self.local)
        }
    }
}
impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.lexical())
    }
}

pub struct NodeData {
    pub kind: NodeKind,
    pub parent: u32,
    pub first_child: u32,
    pub last_child: u32,
    pub next_sibling: u32,
    pub prev_sibling: u32,
    /// one past the last node of this node's subtree (attributes included)
    pub end: u32,
    /// first attribute index (attributes are contiguous after the element); NONE if none
    pub attr_start: u32,
    pub attr_count: u32,
    pub name: Option<QName>,
    pub value: Rc<str>,
    /// namespace declarations made on this element (prefix "" = default)
    pub ns_decls: Vec<(Rc<str>, Rc<str>)>,
    /// attribute flags: is ID / IDREF(S)
    pub is_id: bool,
    pub is_idrefs: bool,
}

static DOC_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn next_doc_id() -> u64 {
    DOC_COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub struct Document {
    pub nodes: Vec<NodeData>,
    pub id: u64,
    pub uri: RefCell<Option<Rc<str>>>,
    pub base_uri: RefCell<Option<Rc<str>>>,
    pub ids: RefCell<Option<HashMap<Rc<str>, u32>>>,
    pub unparsed_entities: HashMap<String, (String, Option<String>)>,
    /// lazily materialised namespace nodes: element index -> list of (prefix, uri)
    pub ns_nodes: RefCell<HashMap<u32, Rc<Vec<(Rc<str>, Rc<str>)>>>>,
    /// whether the root of this tree is a document node
    pub has_doc_node: bool,
    pub stripped: Cell<bool>,
    /// lazily built element-name index: (namespace, local) -> sorted node indices
    pub name_index: RefCell<Option<HashMap<(Rc<str>, Rc<str>), Rc<Vec<u32>>>>>,
}

impl Document {
    /// Sorted indices of elements with the given expanded name.
    pub fn elements_named(&self, ns: &str, local: &str) -> Rc<Vec<u32>> {
        if self.name_index.borrow().is_none() {
            let mut m: HashMap<(Rc<str>, Rc<str>), Vec<u32>> = HashMap::new();
            for (i, n) in self.nodes.iter().enumerate() {
                if n.kind == NodeKind::Element {
                    if let Some(q) = &n.name {
                        let key = (
                            q.ns.clone().unwrap_or_else(|| Rc::from("")),
                            q.local.clone(),
                        );
                        m.entry(key).or_default().push(i as u32);
                    }
                }
            }
            *self.name_index.borrow_mut() =
                Some(m.into_iter().map(|(k, v)| (k, Rc::new(v))).collect());
        }
        let idx = self.name_index.borrow();
        let m = idx.as_ref().unwrap();
        m.get(&(Rc::from(ns), Rc::from(local)))
            .cloned()
            .unwrap_or_default()
    }
    pub fn root(self: &Rc<Self>) -> NodeRef {
        NodeRef {
            doc: self.clone(),
            idx: 0,
            sub: 0,
        }
    }
    pub fn node(self: &Rc<Self>, idx: u32) -> NodeRef {
        NodeRef {
            doc: self.clone(),
            idx,
            sub: 0,
        }
    }
    pub fn build_ids(&self) {
        if self.ids.borrow().is_some() {
            return;
        }
        let mut m = HashMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.kind == NodeKind::Attribute && n.is_id {
                let v: Rc<str> = Rc::from(n.value.trim());
                // ID belongs to the parent element
                m.entry(v).or_insert(n.parent);
            } else if n.kind == NodeKind::Element {
                // element of type ID: not supported without schema
                let _ = i;
            }
        }
        *self.ids.borrow_mut() = Some(m);
    }
}

#[derive(Clone)]
pub struct NodeRef {
    pub doc: Rc<Document>,
    pub idx: u32,
    /// 0 for ordinary nodes; k>0 for the (k-1)th namespace node of element idx
    pub sub: u32,
}

impl PartialEq for NodeRef {
    fn eq(&self, o: &NodeRef) -> bool {
        self.idx == o.idx && self.sub == o.sub && Rc::ptr_eq(&self.doc, &o.doc)
    }
}
impl Eq for NodeRef {}
impl Hash for NodeRef {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.doc.id.hash(h);
        self.idx.hash(h);
        self.sub.hash(h);
    }
}
impl fmt::Debug for NodeRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "Node({:?} {:?} #{}.{})",
            self.kind(),
            self.name(),
            self.idx,
            self.sub
        )
    }
}

impl PartialOrd for NodeRef {
    fn partial_cmp(&self, o: &NodeRef) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for NodeRef {
    fn cmp(&self, o: &NodeRef) -> std::cmp::Ordering {
        (self.doc.id, self.idx, self.sub).cmp(&(o.doc.id, o.idx, o.sub))
    }
}

impl NodeRef {
    #[inline]
    pub fn data(&self) -> &NodeData {
        &self.doc.nodes[self.idx as usize]
    }
    #[inline]
    fn at(&self, idx: u32) -> NodeRef {
        NodeRef {
            doc: self.doc.clone(),
            idx,
            sub: 0,
        }
    }
    fn ns_entry(&self) -> (Rc<str>, Rc<str>) {
        if self.sub == 0 {
            // free-standing namespace node
            let d = self.data();
            return (
                d.name
                    .as_ref()
                    .map(|q| q.local.clone())
                    .unwrap_or_else(|| Rc::from("")),
                d.value.clone(),
            );
        }
        let list = self.namespace_list();
        list[(self.sub - 1) as usize].clone()
    }
    pub fn kind(&self) -> NodeKind {
        if self.sub > 0 {
            NodeKind::Namespace
        } else {
            self.data().kind
        }
    }
    pub fn name(&self) -> Option<QName> {
        if self.sub > 0 {
            let (p, _) = self.ns_entry();
            if p.is_empty() {
                return None;
            }
            return Some(QName {
                prefix: None,
                ns: None,
                local: p,
            });
        }
        self.data().name.clone()
    }
    pub fn name_ref(&self) -> Option<&QName> {
        if self.sub > 0 {
            return None;
        }
        self.data().name.as_ref()
    }
    pub fn local_name(&self) -> Rc<str> {
        if self.sub > 0 {
            return self.ns_entry().0;
        }
        match &self.data().name {
            Some(q) => q.local.clone(),
            None => Rc::from(""),
        }
    }
    pub fn parent(&self) -> Option<NodeRef> {
        if self.sub > 0 {
            return Some(self.at(self.idx));
        }
        let p = self.data().parent;
        if p == NONE {
            None
        } else {
            Some(self.at(p))
        }
    }
    pub fn root(&self) -> NodeRef {
        // the root is the node with no parent; trees are rooted at index 0
        // unless they are fragments built inside a larger arena.
        let mut n = self.idx;
        loop {
            let p = self.doc.nodes[n as usize].parent;
            if p == NONE {
                return self.at(n);
            }
            n = p;
        }
    }
    pub fn first_child(&self) -> Option<NodeRef> {
        if self.sub > 0 {
            return None;
        }
        let c = self.data().first_child;
        if c == NONE {
            None
        } else {
            Some(self.at(c))
        }
    }
    pub fn last_child(&self) -> Option<NodeRef> {
        if self.sub > 0 {
            return None;
        }
        let c = self.data().last_child;
        if c == NONE {
            None
        } else {
            Some(self.at(c))
        }
    }
    pub fn next_sibling(&self) -> Option<NodeRef> {
        if self.sub > 0 {
            return None;
        }
        let d = self.data();
        if d.kind == NodeKind::Attribute {
            return None;
        }
        if d.next_sibling == NONE {
            None
        } else {
            Some(self.at(d.next_sibling))
        }
    }
    pub fn prev_sibling(&self) -> Option<NodeRef> {
        if self.sub > 0 {
            return None;
        }
        let d = self.data();
        if d.kind == NodeKind::Attribute {
            return None;
        }
        if d.prev_sibling == NONE {
            None
        } else {
            Some(self.at(d.prev_sibling))
        }
    }
    pub fn children(&self) -> ChildIter {
        ChildIter {
            doc: self.doc.clone(),
            next: if self.sub > 0 {
                NONE
            } else {
                self.data().first_child
            },
        }
    }
    pub fn attributes(&self) -> impl Iterator<Item = NodeRef> + '_ {
        let (s, c) = if self.sub > 0 || self.data().kind != NodeKind::Element {
            (0, 0)
        } else {
            (self.data().attr_start, self.data().attr_count)
        };
        (s..s + c).map(move |i| self.at(i))
    }
    pub fn attribute(&self, ns: &str, local: &str) -> Option<NodeRef> {
        self.attributes().find(|a| {
            a.data()
                .name
                .as_ref()
                .map(|q| q.is(ns, local))
                .unwrap_or(false)
        })
    }
    pub fn attr_value(&self, local: &str) -> Option<Rc<str>> {
        self.attribute("", local).map(|a| a.data().value.clone())
    }
    /// descendants in document order (not including attributes or self)
    pub fn descendants(&self) -> DescIter {
        let (start, end) = if self.sub > 0 {
            (0, 0)
        } else {
            let d = self.data();
            if d.kind == NodeKind::Attribute {
                (0, 0)
            } else {
                (self.idx + 1, d.end)
            }
        };
        DescIter {
            doc: self.doc.clone(),
            cur: start,
            end,
        }
    }
    pub fn is_ancestor_of(&self, other: &NodeRef) -> bool {
        // proper ancestor
        if !Rc::ptr_eq(&self.doc, &other.doc) || self.sub > 0 {
            return false;
        }
        if other.sub > 0 {
            return self.idx <= other.idx && other.idx < self.data().end;
        }
        self.idx < other.idx && other.idx < self.data().end
    }

    pub fn string_value(&self) -> String {
        match self.kind() {
            NodeKind::Document | NodeKind::Element => {
                let d = self.data();
                let mut s = String::new();
                for i in self.idx + 1..d.end {
                    let n = &self.doc.nodes[i as usize];
                    if n.kind == NodeKind::Text {
                        s.push_str(&n.value);
                    }
                }
                s
            }
            NodeKind::Namespace => self.ns_entry().1.to_string(),
            _ => self.data().value.to_string(),
        }
    }
    pub fn string_value_rc(&self) -> Rc<str> {
        match self.kind() {
            NodeKind::Document | NodeKind::Element => {
                // fast path: single text child
                let d = self.data();
                if d.first_child != NONE && d.first_child == d.last_child {
                    let c = &self.doc.nodes[d.first_child as usize];
                    if c.kind == NodeKind::Text {
                        return c.value.clone();
                    }
                }
                Rc::from(self.string_value())
            }
            NodeKind::Namespace => self.ns_entry().1,
            _ => self.data().value.clone(),
        }
    }

    /// in-scope namespaces of an element as (prefix, uri), prefix "" for default
    pub fn in_scope_namespaces(&self) -> Vec<(Rc<str>, Rc<str>)> {
        let mut out: Vec<(Rc<str>, Rc<str>)> = vec![(Rc::from("xml"), Rc::from(XML_NS))];
        let mut chain = vec![];
        let mut cur = Some(self.clone());
        while let Some(n) = cur {
            if n.kind() == NodeKind::Element {
                chain.push(n.idx);
            }
            cur = n.parent();
        }
        let mut map: Vec<(Rc<str>, Rc<str>)> = Vec::new();
        for idx in chain.iter().rev() {
            for (p, u) in &self.doc.nodes[*idx as usize].ns_decls {
                if let Some(e) = map.iter_mut().find(|(pp, _)| pp == p) {
                    e.1 = u.clone();
                } else {
                    map.push((p.clone(), u.clone()));
                }
            }
        }
        for (p, u) in map {
            if u.is_empty() {
                continue; // undeclaration
            }
            if &*p == "xml" {
                continue;
            }
            out.push((p, u));
        }
        out
    }
    fn namespace_list(&self) -> Rc<Vec<(Rc<str>, Rc<str>)>> {
        let mut cache = self.doc.ns_nodes.borrow_mut();
        cache
            .entry(self.idx)
            .or_insert_with(|| Rc::new(self.at(self.idx).in_scope_namespaces()))
            .clone()
    }
    pub fn namespace_nodes(&self) -> Vec<NodeRef> {
        if self.sub > 0 || self.kind() != NodeKind::Element {
            return vec![];
        }
        let n = self.namespace_list().len() as u32;
        (1..=n)
            .map(|k| NodeRef {
                doc: self.doc.clone(),
                idx: self.idx,
                sub: k,
            })
            .collect()
    }
    pub fn lookup_prefix(&self, prefix: &str) -> Option<Rc<str>> {
        if prefix == "xml" {
            return Some(Rc::from(XML_NS));
        }
        let mut cur = Some(self.clone());
        while let Some(n) = cur {
            if n.sub == 0 && n.kind() == NodeKind::Element {
                for (p, u) in &n.data().ns_decls {
                    if &**p == prefix {
                        return if u.is_empty() { None } else { Some(u.clone()) };
                    }
                }
            }
            cur = n.parent();
        }
        None
    }
    pub fn base_uri(&self) -> Option<String> {
        // walk up collecting xml:base
        let mut bases: Vec<Rc<str>> = vec![];
        let mut cur = Some(self.clone());
        let mut first = true;
        while let Some(n) = cur {
            let k = n.kind();
            if k == NodeKind::Element {
                if let Some(a) = n.attribute(XML_NS, "base") {
                    bases.push(a.data().value.clone());
                }
            } else if (k == NodeKind::Attribute
                || k == NodeKind::Text
                || k == NodeKind::Comment
                || k == NodeKind::Namespace)
                && first
                && k == NodeKind::Namespace
            {
                return None;
            }
            first = false;
            if n.parent().is_none() {
                // root: document base
                if n.kind() == NodeKind::Document || true {
                    if let Some(b) = n.doc.base_uri.borrow().as_ref() {
                        if n.idx == 0 {
                            bases.push(b.clone());
                        }
                    }
                }
                break;
            }
            cur = n.parent();
        }
        let mut result: Option<String> = None;
        for b in bases.iter().rev() {
            result = Some(match result {
                None => b.to_string(),
                Some(base) => crate::uri::resolve(b, &base).unwrap_or_else(|| b.to_string()),
            });
        }
        result
    }
    pub fn document_uri(&self) -> Option<Rc<str>> {
        if self.kind() == NodeKind::Document && self.idx == 0 {
            self.doc.uri.borrow().clone()
        } else {
            None
        }
    }
    pub fn same_doc(&self, o: &NodeRef) -> bool {
        Rc::ptr_eq(&self.doc, &o.doc)
    }
    /// generate-id style identifier
    pub fn gen_id(&self) -> String {
        if self.sub > 0 {
            format!("d{}n{}s{}", self.doc.id, self.idx, self.sub)
        } else {
            format!("d{}n{}", self.doc.id, self.idx)
        }
    }
    pub fn is_id(&self) -> bool {
        self.sub == 0 && self.data().is_id
    }
    pub fn is_idrefs(&self) -> bool {
        self.sub == 0 && self.data().is_idrefs
    }
    pub fn value(&self) -> Rc<str> {
        if self.sub > 0 {
            return self.ns_entry().1;
        }
        self.data().value.clone()
    }
}

pub struct ChildIter {
    doc: Rc<Document>,
    next: u32,
}
impl Iterator for ChildIter {
    type Item = NodeRef;
    fn next(&mut self) -> Option<NodeRef> {
        if self.next == NONE {
            return None;
        }
        let i = self.next;
        self.next = self.doc.nodes[i as usize].next_sibling;
        Some(NodeRef {
            doc: self.doc.clone(),
            idx: i,
            sub: 0,
        })
    }
}

pub struct DescIter {
    doc: Rc<Document>,
    cur: u32,
    end: u32,
}
impl Iterator for DescIter {
    type Item = NodeRef;
    fn next(&mut self) -> Option<NodeRef> {
        while self.cur < self.end {
            let i = self.cur;
            self.cur += 1;
            if self.doc.nodes[i as usize].kind != NodeKind::Attribute {
                return Some(NodeRef {
                    doc: self.doc.clone(),
                    idx: i,
                    sub: 0,
                });
            }
        }
        None
    }
}

/// Incremental tree builder; nodes are appended in document order.
pub struct TreeBuilder {
    pub nodes: Vec<NodeData>,
    stack: Vec<u32>,
    /// element whose start tag is still open for attributes
    open_start: bool,
    /// namespace scope stack for fixup: (depth, prefix, uri)
    ns_scope: Vec<(usize, Rc<str>, Rc<str>)>,
    pub fixup: bool,
    pub has_doc_node: bool,
    prefix_counter: u32,
    /// roots created by the builder (parentless nodes) when building fragments
    pub roots: Vec<u32>,
    /// namespace bindings invented by fixup (element index, prefix)
    fixup_decls: Vec<(u32, Rc<str>)>,
}

fn new_node(kind: NodeKind, parent: u32, name: Option<QName>, value: Rc<str>) -> NodeData {
    NodeData {
        kind,
        parent,
        first_child: NONE,
        last_child: NONE,
        next_sibling: NONE,
        prev_sibling: NONE,
        end: 0,
        attr_start: NONE,
        attr_count: 0,
        name,
        value,
        ns_decls: Vec::new(),
        is_id: false,
        is_idrefs: false,
    }
}

thread_local! {
    static EMPTY: Rc<str> = Rc::from("");
}
fn empty() -> Rc<str> {
    EMPTY.with(|e| e.clone())
}

#[derive(Debug, Clone)]
pub struct BuildError(pub &'static str, pub String);

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeBuilder {
    pub fn new() -> TreeBuilder {
        TreeBuilder {
            nodes: Vec::new(),
            stack: Vec::new(),
            open_start: false,
            ns_scope: Vec::new(),
            fixup: false,
            has_doc_node: false,
            prefix_counter: 0,
            roots: Vec::new(),
            fixup_decls: Vec::new(),
        }
    }
    pub fn depth(&self) -> usize {
        self.stack.len()
    }
    pub fn current(&self) -> u32 {
        *self.stack.last().unwrap_or(&NONE)
    }
    fn append(&mut self, mut nd: NodeData) -> u32 {
        let idx = self.nodes.len() as u32;
        let parent = self.current();
        nd.parent = parent;
        nd.end = idx + 1;
        if parent != NONE {
            let p = &mut self.nodes[parent as usize];
            if p.last_child == NONE {
                p.first_child = idx;
            } else {
                let last = p.last_child;
                self.nodes[last as usize].next_sibling = idx;
                nd.prev_sibling = last;
            }
            self.nodes[parent as usize].last_child = idx;
        } else {
            self.roots.push(idx);
        }
        self.nodes.push(nd);
        idx
    }
    fn close_start(&mut self) {
        self.open_start = false;
    }
    pub fn start_document(&mut self) {
        let idx = self.append(new_node(NodeKind::Document, NONE, None, empty()));
        self.stack.push(idx);
        if idx == 0 {
            self.has_doc_node = true;
        }
    }
    pub fn end_document(&mut self) {
        self.end_element();
    }
    /// start an element; ns_decls are the declarations written on the element
    pub fn start_element(&mut self, name: QName, ns_decls: Vec<(Rc<str>, Rc<str>)>) -> u32 {
        self.close_start();
        let depth = self.stack.len() + 1;
        let mut nd = new_node(NodeKind::Element, NONE, Some(name), empty());
        for (p, u) in &ns_decls {
            self.ns_scope.push((depth, p.clone(), u.clone()));
        }
        nd.ns_decls = ns_decls;
        let idx = self.append(nd);
        self.stack.push(idx);
        self.open_start = true;
        if self.fixup {
            let name = self.nodes[idx as usize].name.clone().unwrap();
            let fixed = self.fix_name(name, true);
            self.nodes[idx as usize].name = Some(fixed);
        }
        idx
    }
    pub fn is_start_open(&self) -> bool {
        self.open_start
    }
    fn scope_lookup(&self, prefix: &str) -> Option<Rc<str>> {
        if prefix == "xml" {
            return Some(Rc::from(XML_NS));
        }
        for (_, p, u) in self.ns_scope.iter().rev() {
            if &**p == prefix {
                return Some(u.clone());
            }
        }
        None
    }
    fn declare(&mut self, prefix: Rc<str>, uri: Rc<str>) {
        let depth = self.stack.len();
        let cur = self.current();
        let nd = &mut self.nodes[cur as usize];
        if let Some(e) = nd.ns_decls.iter_mut().find(|(p, _)| *p == prefix) {
            e.1 = uri.clone();
        } else {
            nd.ns_decls.push((prefix.clone(), uri.clone()));
        }
        self.ns_scope.push((depth, prefix, uri));
    }
    /// namespace fixup for an element or attribute name
    fn fix_name(&mut self, name: QName, is_elem: bool) -> QName {
        let uri = name.ns_str().to_string();
        let prefix = name.prefix_str().to_string();
        if uri.is_empty() {
            if is_elem && !prefix.is_empty() {
                return QName {
                    prefix: None,
                    ns: None,
                    local: name.local,
                };
            }
            if is_elem {
                // ensure default namespace is undeclared
                if let Some(d) = self.scope_lookup("") {
                    if !d.is_empty() {
                        self.declare(empty(), empty());
                    }
                }
            }
            return name;
        }
        if uri == XML_NS {
            return name.with_prefix(Some(Rc::from("xml")));
        }
        if !is_elem && prefix.is_empty() {
            // attributes in a namespace need a prefix
            // find an existing prefix bound to uri
            let found = self
                .ns_scope
                .iter()
                .rev()
                .find(|(_, p, u)| {
                    !p.is_empty() && **u == uri && self.scope_lookup(p).as_deref() == Some(&uri)
                })
                .map(|(_, p, _)| p.clone());
            if let Some(p) = found {
                return name.with_prefix(Some(p));
            }
            let p = self.fresh_prefix(&uri);
            self.declare(p.clone(), Rc::from(uri.as_str()));
            return name.with_prefix(Some(p));
        }
        match self.scope_lookup(&prefix) {
            Some(u) if *u == *uri => name,
            Some(_) | None => {
                // is the prefix declared on the current element already (conflict)?
                let cur = self.current();
                let conflict = self.nodes[cur as usize]
                    .ns_decls
                    .iter()
                    .any(|(p, u)| **p == *prefix && **u != *uri);
                if conflict {
                    // reuse another existing binding or invent one
                    let found = self
                        .ns_scope
                        .iter()
                        .rev()
                        .find(|(_, p, u)| {
                            (is_elem || !p.is_empty())
                                && **u == *uri
                                && self.scope_lookup(p).as_deref() == Some(&uri)
                        })
                        .map(|(_, p, _)| p.clone());
                    let p = match found {
                        Some(p) => p,
                        None => {
                            let p = self.fresh_prefix(&uri);
                            self.declare(p.clone(), Rc::from(uri.as_str()));
                            p
                        }
                    };
                    let p = if p.is_empty() { None } else { Some(p) };
                    return name.with_prefix(p);
                }
                self.declare(Rc::from(prefix.as_str()), Rc::from(uri.as_str()));
                let cur = self.current();
                self.fixup_decls.push((cur, Rc::from(prefix.as_str())));
                name
            }
        }
    }
    fn fresh_prefix(&mut self, _uri: &str) -> Rc<str> {
        loop {
            self.prefix_counter += 1;
            let p = format!("ns{}", self.prefix_counter - 1);
            if self.scope_lookup(&p).is_none() {
                return Rc::from(p.as_str());
            }
        }
    }
    /// add a namespace node to the open element
    pub fn namespace(&mut self, prefix: Rc<str>, uri: Rc<str>) -> Result<(), BuildError> {
        let cur = self.current();
        if cur == NONE || self.nodes[cur as usize].kind != NodeKind::Element {
            return Err(BuildError(
                "XTDE0420",
                "namespace node outside element".into(),
            ));
        }
        if !self.open_start {
            return Err(BuildError(
                "XTDE0410",
                "namespace node added after children".into(),
            ));
        }
        if let Some((_, u)) = self.nodes[cur as usize]
            .ns_decls
            .iter()
            .find(|(p, _)| *p == prefix)
            .cloned()
        {
            if u != uri {
                let ename = self.nodes[cur as usize].name.clone().unwrap();
                let explicit = self.nodes[cur as usize]
                    .ns_decls
                    .iter()
                    .filter(|(p, _)| *p == prefix)
                    .count();
                let invented = self
                    .fixup_decls
                    .iter()
                    .any(|(e, p)| *e == cur && *p == prefix);
                if self.fixup
                    && invented
                    && !prefix.is_empty()
                    && ename.prefix_str() == &*prefix
                    && ename.ns_str() == &*u
                    && explicit == 1
                {
                    // the conflicting binding only serves the element name: move the element to a fresh prefix
                    let np = self.fresh_prefix(&u);
                    let nd = &mut self.nodes[cur as usize];
                    for d in nd.ns_decls.iter_mut() {
                        if d.0 == prefix {
                            d.0 = np.clone();
                        }
                    }
                    nd.name = Some(ename.with_prefix(Some(np.clone())));
                    for sc in self.ns_scope.iter_mut().rev() {
                        if sc.1 == prefix && sc.2 == u {
                            sc.1 = np.clone();
                            break;
                        }
                    }
                    self.declare(prefix, uri);
                    return Ok(());
                }
                return Err(BuildError(
                    "XTDE0430",
                    format!("namespace prefix '{}' conflicts", prefix),
                ));
            }
            return Ok(());
        }
        // conflict with element name's own prefix binding
        let ename = self.nodes[cur as usize].name.clone().unwrap();
        if ename.prefix_str() == &*prefix && ename.ns_str() != &*uri {
            if prefix.is_empty() && self.fixup && !ename.ns_str().is_empty() {
                return Err(BuildError(
                    "XTDE0430",
                    "default namespace conflicts with element name".into(),
                ));
            }
            if prefix.is_empty() && ename.ns_str().is_empty() {
                // element in no namespace: cannot set a default ns
                return Err(BuildError(
                    "XTDE0440",
                    "default namespace declared for no-namespace element".into(),
                ));
            }
        }
        self.declare(prefix, uri);
        Ok(())
    }
    pub fn attribute(&mut self, name: QName, value: Rc<str>) -> Result<u32, BuildError> {
        let cur = self.current();
        if cur == NONE || self.nodes[cur as usize].kind != NodeKind::Element {
            return Err(BuildError(
                "XTDE0420",
                "attribute node outside element".into(),
            ));
        }
        if !self.open_start {
            return Err(BuildError(
                "XTDE0410",
                "attribute added after children".into(),
            ));
        }
        let name = if self.fixup {
            self.fix_name(name, false)
        } else {
            name
        };
        // replace existing attribute of same name
        let (s, c) = (
            self.nodes[cur as usize].attr_start,
            self.nodes[cur as usize].attr_count,
        );
        if c > 0 {
            for i in s..s + c {
                if self.nodes[i as usize].name.as_ref() == Some(&name) {
                    self.nodes[i as usize].value = value;
                    self.nodes[i as usize].name = Some(name);
                    return Ok(i);
                }
            }
        }
        let idx = self.nodes.len() as u32;
        let mut nd = new_node(NodeKind::Attribute, cur, Some(name), value);
        nd.end = idx + 1;
        let is_id = nd
            .name
            .as_ref()
            .map(|q| q.is(XML_NS, "id"))
            .unwrap_or(false);
        nd.is_id = is_id;
        if is_id {
            let v: String = nd.value.split_whitespace().collect::<Vec<_>>().join(" ");
            nd.value = Rc::from(v);
        }
        self.nodes.push(nd);
        let e = &mut self.nodes[cur as usize];
        if e.attr_count == 0 {
            e.attr_start = idx;
        }
        e.attr_count += 1;
        Ok(idx)
    }
    /// a parentless attribute node
    pub fn free_attribute(&mut self, name: QName, value: Rc<str>) -> u32 {
        let idx = self.nodes.len() as u32;
        let mut nd = new_node(NodeKind::Attribute, NONE, Some(name), value);
        nd.end = idx + 1;
        nd.is_id = nd
            .name
            .as_ref()
            .map(|q| q.is(XML_NS, "id"))
            .unwrap_or(false);
        self.nodes.push(nd);
        self.roots.push(idx);
        idx
    }
    pub fn free_namespace(&mut self, prefix: Rc<str>, uri: Rc<str>) -> u32 {
        // represented as an element-less namespace: we model it as a text-like node
        let idx = self.nodes.len() as u32;
        let mut nd = new_node(
            NodeKind::Namespace,
            NONE,
            if prefix.is_empty() {
                None
            } else {
                Some(QName {
                    prefix: None,
                    ns: None,
                    local: prefix,
                })
            },
            uri,
        );
        nd.end = idx + 1;
        self.nodes.push(nd);
        self.roots.push(idx);
        idx
    }
    pub fn set_attr_flags(&mut self, idx: u32, is_id: bool, is_idrefs: bool) {
        self.nodes[idx as usize].is_id = is_id;
        self.nodes[idx as usize].is_idrefs = is_idrefs;
    }
    pub fn text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.close_start();
        let cur = self.current();
        if cur != NONE {
            let last = self.nodes[cur as usize].last_child;
            if last != NONE
                && last as usize == self.nodes.len() - 1
                && self.nodes[last as usize].kind == NodeKind::Text
            {
                let mut v = String::with_capacity(self.nodes[last as usize].value.len() + s.len());
                v.push_str(&self.nodes[last as usize].value);
                v.push_str(s);
                self.nodes[last as usize].value = Rc::from(v);
                return;
            }
        }
        self.append(new_node(NodeKind::Text, NONE, None, Rc::from(s)));
    }
    pub fn text_rc(&mut self, s: Rc<str>) {
        if s.is_empty() {
            return;
        }
        let cur = self.current();
        if cur != NONE {
            let last = self.nodes[cur as usize].last_child;
            if last != NONE
                && last as usize == self.nodes.len() - 1
                && self.nodes[last as usize].kind == NodeKind::Text
            {
                self.text(&s);
                return;
            }
        }
        self.close_start();
        self.append(new_node(NodeKind::Text, NONE, None, s));
    }
    pub fn comment(&mut self, s: &str) {
        self.close_start();
        self.append(new_node(NodeKind::Comment, NONE, None, Rc::from(s)));
    }
    pub fn pi(&mut self, target: &str, data: &str) {
        self.close_start();
        self.append(new_node(
            NodeKind::PI,
            NONE,
            Some(QName::local(target)),
            Rc::from(data),
        ));
    }
    pub fn end_element(&mut self) {
        self.close_start();
        let depth = self.stack.len();
        if let Some(idx) = self.stack.pop() {
            let end = self.nodes.len() as u32;
            self.nodes[idx as usize].end = end;
        }
        while let Some((d, _, _)) = self.ns_scope.last() {
            if *d >= depth {
                self.ns_scope.pop();
            } else {
                break;
            }
        }
    }
    /// Copy a node (deep) from another tree into the builder at the current position.
    pub fn copy_node(&mut self, n: &NodeRef, copy_ns: bool) -> Result<(), BuildError> {
        match n.kind() {
            NodeKind::Document => {
                for c in n.children() {
                    self.copy_node(&c, copy_ns)?;
                }
            }
            NodeKind::Element => {
                let decls = if copy_ns {
                    let mut d: Vec<(Rc<str>, Rc<str>)> = n
                        .in_scope_namespaces()
                        .into_iter()
                        .filter(|(p, _)| &**p != "xml")
                        .collect();
                    // if parent has default ns but element has none, undeclare
                    if !d.iter().any(|(p, _)| p.is_empty()) {
                        if let Some(u) = self.scope_lookup("") {
                            if !u.is_empty() {
                                d.push((empty(), empty()));
                            }
                        }
                    }
                    // drop declarations already in scope
                    d.retain(|(p, u)| {
                        self.scope_lookup(p).as_deref() != Some(&**u)
                            || (p.is_empty()
                                && u.is_empty()
                                && self
                                    .scope_lookup("")
                                    .map(|x| !x.is_empty())
                                    .unwrap_or(false))
                    });
                    d
                } else {
                    vec![]
                };
                self.start_element(n.name().unwrap(), decls);
                // ensure element's own namespace is declared
                if !self.fixup {
                    let nm = n.name().unwrap();
                    let p = nm.prefix.clone().unwrap_or_else(empty);
                    let u = nm.ns.clone().unwrap_or_else(empty);
                    if self.scope_lookup(&p).as_deref() != Some(&*u)
                        && !(u.is_empty() && self.scope_lookup(&p).is_none())
                    {
                        self.declare(p, u);
                    }
                }
                for a in n.attributes() {
                    let i = self.attribute(a.name().unwrap(), a.value())?;
                    let (id, idr) = (a.data().is_id, a.data().is_idrefs);
                    self.set_attr_flags(i, id, idr);
                }
                for c in n.children() {
                    self.copy_node(&c, copy_ns)?;
                }
                self.end_element();
            }
            NodeKind::Attribute => {
                self.attribute(n.name().unwrap(), n.value())?;
            }
            NodeKind::Text => self.text_rc(n.value()),
            NodeKind::Comment => self.comment(&n.value()),
            NodeKind::PI => self.pi(&n.local_name(), &n.value()),
            NodeKind::Namespace => {
                let p = n.name().map(|q| q.local).unwrap_or_else(empty);
                self.namespace(p, n.value())?;
            }
        }
        Ok(())
    }
    pub fn finish(mut self) -> Rc<Document> {
        while !self.stack.is_empty() {
            self.end_element();
        }
        let has_doc = self
            .nodes
            .first()
            .map(|n| n.kind == NodeKind::Document)
            .unwrap_or(false);
        Rc::new(Document {
            nodes: self.nodes,
            id: next_doc_id(),
            uri: RefCell::new(None),
            base_uri: RefCell::new(None),
            ids: RefCell::new(None),
            unparsed_entities: HashMap::new(),
            ns_nodes: RefCell::new(HashMap::new()),
            has_doc_node: has_doc,
            stripped: Cell::new(false),
            name_index: RefCell::new(None),
        })
    }
    pub fn finish_with_roots(self) -> (Rc<Document>, Vec<u32>) {
        let roots = self.roots.clone();
        (self.finish(), roots)
    }
}
