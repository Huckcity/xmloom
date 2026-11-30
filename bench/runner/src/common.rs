use std::rc::Rc;
use xmloom::xml::tree::*;

pub fn attr(n: &NodeRef, name: &str) -> Option<String> {
    n.attr_value(name).map(|v| v.to_string())
}

pub fn children(n: &NodeRef) -> Vec<NodeRef> {
    n.children()
        .filter(|c| c.kind() == NodeKind::Element)
        .collect()
}

pub fn doc_elem(d: &Rc<Document>) -> NodeRef {
    d.root()
        .children()
        .find(|c| c.kind() == NodeKind::Element)
        .unwrap()
}

thread_local! {
    pub static CUR_DIR: std::cell::RefCell<std::path::PathBuf> = const { std::cell::RefCell::new(std::path::PathBuf::new()) };
}
