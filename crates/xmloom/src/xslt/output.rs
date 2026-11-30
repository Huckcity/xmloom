//! Push-mode output sink for sequence constructors.
//!
//! Instructions write events into the top frame: either a sequence collector
//! (items) or a tree under construction. Elements constructed while collecting
//! a sequence open a temporary tree frame that is closed into a single node.

use crate::error::*;
use crate::xdm::item::*;
use crate::xml::tree::*;
use std::rc::Rc;

pub enum Frame {
    Seq(Vec<Item>),
    /// building a tree; `base_depth` is the builder depth at which the frame's
    /// own root (document or element) lives; `seq_root`: frame created implicitly
    /// for a node constructed in sequence mode (closed automatically)
    Tree {
        b: TreeBuilder,
        prev_atomic: bool,
        seq_root: bool,
        is_doc: bool,
    },
}

pub struct Out {
    pub frames: Vec<Frame>,
}

fn berr(e: BuildError) -> XError {
    XError::new(e.0, e.1)
}

impl Default for Out {
    fn default() -> Self {
        Self::new()
    }
}

impl Out {
    pub fn new() -> Out {
        Out { frames: vec![] }
    }
    pub fn push_seq(&mut self) {
        self.frames.push(Frame::Seq(Vec::new()));
    }
    pub fn pop_seq(&mut self) -> Seq {
        // after an error, partially built trees may remain on top: discard them
        loop {
            match self.frames.pop() {
                Some(Frame::Seq(v)) => return v,
                Some(_) => continue,
                None => return vec![],
            }
        }
    }
    /// Start a temporary tree with a document node (xsl:variable without as, xsl:document)
    pub fn push_document(&mut self) {
        let mut b = TreeBuilder::new();
        b.fixup = true;
        b.start_document();
        self.frames.push(Frame::Tree {
            b,
            prev_atomic: false,
            seq_root: false,
            is_doc: true,
        });
    }
    pub fn pop_document(&mut self) -> Rc<Document> {
        loop {
            match self.frames.pop() {
                Some(Frame::Tree {
                    mut b,
                    is_doc: true,
                    seq_root: false,
                    ..
                }) => {
                    b.end_document();
                    return b.finish();
                }
                Some(_) => continue,
                None => return TreeBuilder::new().finish(),
            }
        }
    }
    fn top(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("no output frame")
    }
    pub fn in_tree(&self) -> bool {
        matches!(self.frames.last(), Some(Frame::Tree { .. }))
    }
    /// In a tree, is the parent of new content a document node?
    pub fn parent_is_document(&self) -> bool {
        match self.frames.last() {
            Some(Frame::Tree { b, .. }) => {
                let c = b.current();
                c != NONE && b.nodes[c as usize].kind == NodeKind::Document
            }
            _ => false,
        }
    }

    fn reset_atomic(&mut self) {
        if let Some(Frame::Tree { prev_atomic, .. }) = self.frames.last_mut() {
            *prev_atomic = false;
        }
    }

    /// Append an item to the current output.
    pub fn item(&mut self, it: Item) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                v.push(it);
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => match it {
                Item::Atomic(a) => {
                    let s = a.to_str();
                    if *prev_atomic {
                        b.text(" ");
                    }
                    b.text_rc(s);
                    *prev_atomic = true;
                    Ok(())
                }
                Item::Node(n) => {
                    *prev_atomic = false;
                    match n.kind() {
                        NodeKind::Attribute => {
                            let cur = b.current();
                            if cur != NONE && b.nodes[cur as usize].kind == NodeKind::Document {
                                return Err(XError::new(
                                    "XTDE0420",
                                    "Cannot add an attribute to a document node",
                                ));
                            }
                            b.copy_node(&n, true).map_err(berr)
                        }
                        NodeKind::Namespace => {
                            let cur = b.current();
                            if cur != NONE && b.nodes[cur as usize].kind == NodeKind::Document {
                                return Err(XError::new(
                                    "XTDE0420",
                                    "Cannot add a namespace node to a document node",
                                ));
                            }
                            b.copy_node(&n, true).map_err(berr)
                        }
                        NodeKind::Text => {
                            let v = n.value();
                            if !v.is_empty() {
                                b.text_rc(v);
                            }
                            Ok(())
                        }
                        _ => b.copy_node(&n, true).map_err(berr),
                    }
                }
                Item::Function(_) | Item::Map(_) => Err(XError::new(
                    "XTDE0450",
                    "Cannot add a function item or map to a node tree",
                )),
                Item::Array(a) => {
                    let members = a.members.clone();
                    for m in members {
                        for x in m {
                            self.item(x)?;
                        }
                    }
                    Ok(())
                }
            },
        }
    }

    pub fn items(&mut self, v: Seq) -> XResult<()> {
        if let Some(Frame::Seq(s)) = self.frames.last_mut() {
            s.extend(v);
            return Ok(());
        }
        for i in v {
            self.item(i)?;
        }
        Ok(())
    }

    /// Copy a node with explicit copy-namespaces control.
    pub fn copy_node(&mut self, n: &NodeRef, copy_ns: bool) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                if !copy_ns || n.kind() == NodeKind::Element {
                    let mut b = TreeBuilder::new();
                    b.fixup = true;
                    if n.kind() == NodeKind::Document {
                        b.start_document();
                        for c in n.children() {
                            copy_ns_aware(&mut b, &c, copy_ns, true).map_err(berr)?;
                        }
                        b.end_document();
                        let d = b.finish();
                        v.push(Item::Node(d.root()));
                        return Ok(());
                    }
                    match n.kind() {
                        NodeKind::Attribute => {
                            let i = b.free_attribute(n.name().unwrap(), n.value());
                            let d = b.finish();
                            v.push(Item::Node(d.node(i)));
                        }
                        NodeKind::Namespace => {
                            let i = b.free_namespace(n.local_name(), n.value());
                            let d = b.finish();
                            v.push(Item::Node(d.node(i)));
                        }
                        _ => {
                            copy_ns_aware(&mut b, n, copy_ns, true).map_err(berr)?;
                            let (d, roots) = b.finish_with_roots();
                            v.push(Item::Node(d.node(roots[0])));
                        }
                    }
                    return Ok(());
                }
                let mut b = TreeBuilder::new();
                b.fixup = true;
                match n.kind() {
                    NodeKind::Document => {
                        b.start_document();
                        for c in n.children() {
                            b.copy_node(&c, true).map_err(berr)?;
                        }
                        b.end_document();
                        let d = b.finish();
                        v.push(Item::Node(d.root()));
                    }
                    NodeKind::Attribute => {
                        let i = b.free_attribute(n.name().unwrap(), n.value());
                        let d = b.finish();
                        v.push(Item::Node(d.node(i)));
                    }
                    NodeKind::Namespace => {
                        let i = b.free_namespace(n.local_name(), n.value());
                        let d = b.finish();
                        v.push(Item::Node(d.node(i)));
                    }
                    _ => {
                        b.copy_node(n, true).map_err(berr)?;
                        let (d, roots) = b.finish_with_roots();
                        v.push(Item::Node(d.node(roots[0])));
                    }
                }
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                if n.kind() == NodeKind::Attribute || n.kind() == NodeKind::Namespace {
                    let cur = b.current();
                    if cur != NONE && b.nodes[cur as usize].kind == NodeKind::Document {
                        return Err(XError::new(
                            "XTDE0420",
                            "Cannot add an attribute or namespace node to a document node",
                        ));
                    }
                }
                copy_ns_aware(b, n, copy_ns, true).map_err(berr)
            }
        }
    }

    pub fn start_element(&mut self, name: QName, ns: Vec<(Rc<str>, Rc<str>)>) -> XResult<()> {
        if let Some(Frame::Seq(_)) = self.frames.last() {
            let mut b = TreeBuilder::new();
            b.fixup = true;
            b.start_element(name, ns);
            self.frames.push(Frame::Tree {
                b,
                prev_atomic: false,
                seq_root: true,
                is_doc: false,
            });
            return Ok(());
        }
        match self.top() {
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                // drop redundant declarations
                let ns: Vec<(Rc<str>, Rc<str>)> = ns;
                b.start_element(name, ns);
                Ok(())
            }
            _ => unreachable!(),
        }
    }

    pub fn end_element(&mut self) -> XResult<()> {
        let close_seq = match self.top() {
            Frame::Tree {
                b,
                prev_atomic,
                seq_root,
                ..
            } => {
                *prev_atomic = false;
                b.end_element();
                *seq_root && b.depth() == 0
            }
            _ => panic!("end_element on sequence frame"),
        };
        if close_seq {
            if let Some(Frame::Tree { b, .. }) = self.frames.pop() {
                let (d, roots) = b.finish_with_roots();
                let node = d.node(roots[0]);
                if let Some(Frame::Seq(v)) = self.frames.last_mut() {
                    v.push(Item::Node(node));
                }
            }
        }
        Ok(())
    }

    pub fn attribute(&mut self, name: QName, value: Rc<str>) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                let mut b = TreeBuilder::new();
                let i = b.free_attribute(name, value);
                let d = b.finish();
                v.push(Item::Node(d.node(i)));
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                let cur = b.current();
                if cur != NONE && b.nodes[cur as usize].kind == NodeKind::Document {
                    return Err(XError::new(
                        "XTDE0420",
                        "Cannot add an attribute to a document node",
                    ));
                }
                b.attribute(name, value).map_err(berr)?;
                Ok(())
            }
        }
    }

    pub fn namespace(&mut self, prefix: Rc<str>, uri: Rc<str>) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                let mut b = TreeBuilder::new();
                let i = b.free_namespace(prefix, uri);
                let d = b.finish();
                v.push(Item::Node(d.node(i)));
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                let cur = b.current();
                if cur != NONE && b.nodes[cur as usize].kind == NodeKind::Document {
                    return Err(XError::new(
                        "XTDE0420",
                        "Cannot add a namespace node to a document node",
                    ));
                }
                b.namespace(prefix, uri).map_err(berr)
            }
        }
    }

    /// Text node (from xsl:text, xsl:value-of, literal text)
    pub fn text(&mut self, s: &str) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                if s.is_empty() {
                    // zero-length text nodes are still created in sequence mode
                }
                let mut b = TreeBuilder::new();
                b.start_document();
                b.text(s);
                b.end_document();
                let d = b.finish();
                // detach: text node is child of doc; make a standalone text tree instead
                let mut b2 = TreeBuilder::new();
                let _ = d;
                b2.text(s);
                let (d2, roots) = b2.finish_with_roots();
                if roots.is_empty() {
                    // empty text: represent with an empty text node arena
                    let mut b3 = TreeBuilder::new();
                    b3.nodes.push(empty_text());
                    b3.roots.push(0);
                    let (d3, r3) = b3.finish_with_roots();
                    v.push(Item::Node(d3.node(r3[0])));
                } else {
                    v.push(Item::Node(d2.node(roots[0])));
                }
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                b.text(s);
                Ok(())
            }
        }
    }

    pub fn comment(&mut self, s: &str) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                let mut b = TreeBuilder::new();
                b.comment(s);
                let (d, roots) = b.finish_with_roots();
                v.push(Item::Node(d.node(roots[0])));
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                b.comment(s);
                Ok(())
            }
        }
    }

    pub fn pi(&mut self, target: &str, data: &str) -> XResult<()> {
        match self.top() {
            Frame::Seq(v) => {
                let mut b = TreeBuilder::new();
                b.pi(target, data);
                let (d, roots) = b.finish_with_roots();
                v.push(Item::Node(d.node(roots[0])));
                Ok(())
            }
            Frame::Tree { b, prev_atomic, .. } => {
                *prev_atomic = false;
                b.pi(target, data);
                Ok(())
            }
        }
    }

    pub fn is_start_open(&self) -> bool {
        match self.frames.last() {
            Some(Frame::Tree { b, .. }) => b.is_start_open(),
            _ => false,
        }
    }
}

fn empty_text() -> NodeData {
    NodeData {
        kind: NodeKind::Text,
        parent: NONE,
        first_child: NONE,
        last_child: NONE,
        next_sibling: NONE,
        prev_sibling: NONE,
        end: 1,
        attr_start: NONE,
        attr_count: 0,
        name: None,
        value: Rc::from(""),
        ns_decls: vec![],
        is_id: false,
        is_idrefs: false,
    }
}

/// Deep copy honouring copy-namespaces="no" (only namespaces used by names are kept)
pub fn copy_ns_aware(
    b: &mut TreeBuilder,
    n: &NodeRef,
    copy_ns: bool,
    top: bool,
) -> Result<(), BuildError> {
    if copy_ns {
        return b.copy_node(n, true);
    }
    match n.kind() {
        NodeKind::Element => {
            b.start_element(n.name().unwrap(), vec![]);
            for a in n.attributes() {
                b.attribute(a.name().unwrap(), a.value())?;
            }
            for c in n.children() {
                copy_ns_aware(b, &c, false, false)?;
            }
            b.end_element();
            let _ = top;
            Ok(())
        }
        NodeKind::Document => {
            for c in n.children() {
                copy_ns_aware(b, &c, false, false)?;
            }
            Ok(())
        }
        _ => b.copy_node(n, false),
    }
}
