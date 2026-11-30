//! Compiled expression tree.

use crate::xdm::atomic::AT;
use crate::xdm::compare::{ArithOp, CmpOp};
use crate::xdm::item::Item;
use crate::xdm::types::*;
use crate::xml::tree::QName;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Child,
    Descendant,
    Attribute,
    SelfAxis,
    DescendantOrSelf,
    FollowingSibling,
    Following,
    Namespace,
    Parent,
    Ancestor,
    PrecedingSibling,
    Preceding,
    AncestorOrSelf,
}

impl Axis {
    pub fn is_reverse(self) -> bool {
        matches!(
            self,
            Axis::Parent
                | Axis::Ancestor
                | Axis::PrecedingSibling
                | Axis::Preceding
                | Axis::AncestorOrSelf
        )
    }
    pub fn from_name(s: &str) -> Option<Axis> {
        Some(match s {
            "child" => Axis::Child,
            "descendant" => Axis::Descendant,
            "attribute" => Axis::Attribute,
            "self" => Axis::SelfAxis,
            "descendant-or-self" => Axis::DescendantOrSelf,
            "following-sibling" => Axis::FollowingSibling,
            "following" => Axis::Following,
            "namespace" => Axis::Namespace,
            "parent" => Axis::Parent,
            "ancestor" => Axis::Ancestor,
            "preceding-sibling" => Axis::PrecedingSibling,
            "preceding" => Axis::Preceding,
            "ancestor-or-self" => Axis::AncestorOrSelf,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub enum NodeTest {
    Kind(KindTest),
    Name(NameTest),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeCmp {
    Is,
    Precedes,
    Follows,
}

#[derive(Clone, Debug)]
pub enum KeySpec {
    Name(Rc<str>),
    Int(i128),
    Expr(Box<Expr>),
    Wildcard,
}

/// Reference to a callable function resolved statically.
#[derive(Clone)]
pub enum FnTarget {
    Builtin(&'static crate::xpath::func::BuiltinDef),
    /// user-defined function (XSLT xsl:function), index into the stylesheet function table
    User(usize),
}

impl std::fmt::Debug for FnTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            FnTarget::Builtin(b) => write!(f, "{}", b.name.local),
            FnTarget::User(i) => write!(f, "user#{}", i),
        }
    }
}

#[derive(Debug)]
pub struct InlineFn {
    pub name: Option<QName>,
    pub params: Vec<(usize, SeqType)>,
    pub ret: SeqType,
    pub body: Expr,
    pub frame_size: usize,
    /// (outer slot, inner slot) pairs to capture at creation time
    pub captures: Vec<(usize, usize)>,
    pub param_names: Vec<QName>,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Item),
    Empty,
    Seq(Vec<Expr>),
    Var(usize),
    Global(usize),
    ContextItem,
    Root,
    Path(Box<Expr>, Box<Expr>),
    Step(Axis, NodeTest, Vec<Expr>),
    Filter(Box<Expr>, Vec<Expr>),
    SimpleMap(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    GeneralComp(CmpOp, Box<Expr>, Box<Expr>),
    ValueComp(CmpOp, Box<Expr>, Box<Expr>),
    NodeComp(NodeCmp, Box<Expr>, Box<Expr>),
    Concat(Vec<Expr>),
    Range(Box<Expr>, Box<Expr>),
    Arith(ArithOp, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Plus(Box<Expr>),
    Union(Box<Expr>, Box<Expr>),
    Intersect(Box<Expr>, Box<Expr>),
    Except(Box<Expr>, Box<Expr>),
    InstanceOf(Box<Expr>, SeqType),
    Treat(Box<Expr>, SeqType),
    Castable(Box<Expr>, AT, bool, Option<Rc<Vec<(String, String)>>>),
    Cast(Box<Expr>, AT, bool, Option<Rc<Vec<(String, String)>>>),
    /// cast to a list/union type or a type that needs a namespace resolver
    For(usize, Box<Expr>, Box<Expr>),
    Let(usize, Box<Expr>, Box<Expr>),
    Quantified(bool, Vec<(usize, Expr)>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(FnTarget, Vec<Expr>),
    /// dynamic function call; None argument = placeholder '?'
    DynCall(Box<Expr>, Vec<Option<Expr>>),
    /// partial application of a static function
    Partial(FnTarget, Vec<Option<Expr>>),
    FnRef(FnTarget, usize),
    Inline(Rc<InlineFn>),
    MapCtor(Vec<(Expr, Expr)>),
    ArraySquare(Vec<Expr>),
    ArrayCurly(Box<Expr>),
    Lookup(Box<Expr>, KeySpec),
    UnaryLookup(KeySpec),
    /// XSLT: a sequence constructor evaluated in expression context (used by xsl:function etc.)
    Xslt(usize),
    /// evaluate with a specific static base URI (for base-URI-sensitive functions)
    WithBase(Rc<str>, Box<Expr>),
}
