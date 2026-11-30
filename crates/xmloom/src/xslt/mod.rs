//! XSLT 3.0 compiler and runtime.

pub mod compile;
pub mod exec;
pub mod functions;
pub mod number;
pub mod output;
pub mod pattern;
pub mod syntax;

use crate::xdm::atomic::AT;
use crate::xdm::types::SeqType;
use crate::xml::serialize::SerParams;
use crate::xml::tree::QName;
use crate::xpath::ast::Expr;
use crate::xpath::format::DecimalFormat;
use crate::xpath::parser::StaticContext;
use pattern::Pattern;
use std::collections::HashMap;
use std::rc::Rc;

pub use compile::{
    compile_stylesheet, compile_stylesheet_file, compile_stylesheet_file_with, CompileOptions,
    PackageSource,
};
pub use exec::{Transform, TransformResult};

#[derive(Clone, Debug)]
pub enum AvtPart {
    Lit(Rc<str>),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Avt {
    pub parts: Vec<AvtPart>,
}

impl Avt {
    pub fn lit(s: &str) -> Avt {
        Avt {
            parts: vec![AvtPart::Lit(Rc::from(s))],
        }
    }
    pub fn as_literal(&self) -> Option<&str> {
        match self.parts.as_slice() {
            [AvtPart::Lit(s)] => Some(s),
            [] => Some(""),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SortKey {
    pub select: Option<Expr>,
    pub body: Option<Body>,
    pub order: Option<Avt>,
    pub data_type: Option<Avt>,
    pub case_order: Option<Avt>,
    pub lang: Option<Avt>,
    pub collation: Option<Avt>,
    pub stable: Option<Avt>,
}

#[derive(Clone, Debug)]
pub struct WithParam {
    pub name: QName,
    pub value: VarValue,
    pub tunnel: bool,
}

#[derive(Clone, Debug)]
pub enum VarValue {
    Select(Expr, Option<SeqType>),
    /// body evaluated to a temporary tree (document node) when no `as`
    Tree(Body, Option<Rc<str>>),
    /// body evaluated as a sequence with type
    Seq(Body, SeqType),
    Empty(Option<SeqType>),
}

#[derive(Clone, Debug)]
pub enum ModeRef {
    Default,
    Current,
    Named(QName),
    Unnamed,
}

#[derive(Clone, Debug)]
pub enum GroupKind {
    By(Expr),
    Adjacent(Expr),
    StartingWith(Pattern),
    EndingWith(Pattern),
}

#[derive(Clone, Debug)]
pub struct NumberSpec {
    pub value: Option<Expr>,
    pub select: Option<Expr>,
    pub level: String,
    pub count: Option<Pattern>,
    pub from: Option<Pattern>,
    pub format: Avt,
    pub lang: Option<Avt>,
    pub letter_value: Option<Avt>,
    pub ordinal: Option<Avt>,
    pub grouping_separator: Option<Avt>,
    pub grouping_size: Option<Avt>,
    pub start_at: Option<Avt>,
}

#[derive(Clone, Debug)]
pub struct CatchClause {
    pub errors: Vec<crate::xdm::types::NameTest>,
    pub body: Body,
    pub slots: [usize; 7],
}

pub type Body = Vec<Instr>;

#[derive(Clone, Debug)]
pub enum Instr {
    Text(Rc<str>),
    /// text value template: parts joined (each expression value space-separated)
    Tvt(Vec<AvtPart>),
    ValueOf {
        select: Option<Expr>,
        body: Option<Body>,
        sep: Option<Avt>,
    },
    Sequence(Expr),
    SequenceBody(Body),
    Lre {
        name: QName,
        ns: Vec<(Rc<str>, Rc<str>)>,
        attrs: Vec<(QName, Avt)>,
        attr_sets: Vec<QName>,
        body: Body,
    },
    Element {
        name: Avt,
        ns: Option<Avt>,
        attr_sets: Vec<QName>,
        body: Body,
        ns_ctx: Rc<Vec<(String, String)>>,
        default_ns: Option<String>,
        inherit: bool,
    },
    Attribute {
        name: Avt,
        ns: Option<Avt>,
        select: Option<Expr>,
        body: Option<Body>,
        sep: Option<Avt>,
        ns_ctx: Rc<Vec<(String, String)>>,
    },
    Comment {
        select: Option<Expr>,
        body: Option<Body>,
    },
    PI {
        name: Avt,
        select: Option<Expr>,
        body: Option<Body>,
    },
    Namespace {
        name: Avt,
        select: Option<Expr>,
        body: Option<Body>,
    },
    Document {
        body: Body,
    },
    Copy {
        select: Option<Expr>,
        body: Body,
        copy_ns: bool,
        attr_sets: Vec<QName>,
    },
    CopyOf {
        select: Expr,
        copy_ns: bool,
    },
    ApplyTemplates {
        select: Option<Expr>,
        mode: ModeRef,
        sorts: Vec<SortKey>,
        params: Vec<WithParam>,
    },
    ApplyImports {
        params: Vec<WithParam>,
    },
    NextMatch {
        params: Vec<WithParam>,
    },
    CallTemplate {
        name: QName,
        params: Vec<WithParam>,
        compat: bool,
    },
    ForEach {
        select: Expr,
        sorts: Vec<SortKey>,
        body: Body,
    },
    ForEachGroup {
        select: Expr,
        kind: GroupKind,
        sorts: Vec<SortKey>,
        body: Body,
        collation: Option<Avt>,
        composite: bool,
    },
    If {
        test: Expr,
        body: Body,
    },
    Choose {
        whens: Vec<(Expr, Body)>,
        otherwise: Option<Body>,
    },
    Variable {
        slot: usize,
        value: VarValue,
    },
    Message {
        select: Option<Expr>,
        body: Body,
        terminate: Option<Avt>,
        code: Option<Avt>,
    },
    Number(Box<NumberSpec>),
    AnalyzeString {
        select: Expr,
        regex: Avt,
        flags: Option<Avt>,
        matching: Option<Body>,
        non_matching: Option<Body>,
    },
    ResultDocument {
        href: Option<Avt>,
        format: Option<Avt>,
        props: Vec<(String, Avt)>,
        body: Body,
        ns_ctx: Rc<Vec<(String, String)>>,
    },
    Try {
        body: Body,
        catches: Vec<CatchClause>,
        rollback: bool,
    },
    Iterate {
        select: Expr,
        params: Vec<(usize, VarValue)>,
        body: Body,
        on_completion: Option<Body>,
    },
    NextIteration {
        params: Vec<(usize, VarValue)>,
    },
    Break {
        body: Body,
    },
    WherePopulated {
        body: Body,
    },
    OnEmpty {
        body: Body,
    },
    OnNonEmpty {
        body: Body,
    },
    Map {
        body: Body,
    },
    MapEntry {
        key: Expr,
        value: VarValue,
    },
    Evaluate {
        xpath: Expr,
        context_item: Option<Expr>,
        with_params: Vec<(QName, VarValue)>,
        params_map: Option<Expr>,
        ns_ctx: Rc<Vec<(String, String)>>,
        default_ns: Option<String>,
        base_uri: Option<String>,
        as_type: Option<SeqType>,
        ns_context_expr: Option<Expr>,
    },
    Assert {
        test: Expr,
        select: Option<Expr>,
        body: Body,
        code: Option<Avt>,
    },
    PerformSort {
        select: Option<Expr>,
        sorts: Vec<SortKey>,
        body: Body,
    },
    SourceDocument {
        href: Avt,
        body: Body,
    },
    Fork {
        body: Body,
    },
    Merge {
        sources: Vec<MergeSource>,
        action: Body,
    },
    Error(String, String),
    Fallback,
}

#[derive(Clone, Debug)]
pub struct MergeSource {
    pub name: Option<String>,
    pub for_each_item: Option<Expr>,
    pub for_each_source: Option<Expr>,
    pub select: Expr,
    pub keys: Vec<SortKey>,
    pub sort_before_merge: bool,
}

#[derive(Clone, Debug)]
pub struct ParamDef {
    pub name: QName,
    pub slot: usize,
    pub value: VarValue,
    pub required: bool,
    pub tunnel: bool,
    pub as_type: Option<SeqType>,
    pub implicit_default: bool,
}

#[derive(Clone, Debug)]
pub struct Template {
    pub pattern: Option<Pattern>,
    pub priority: f64,
    pub precedence: i32,
    pub order: usize,
    pub name: Option<QName>,
    pub modes: Vec<Option<QName>>,
    pub all_modes: bool,
    pub params: Vec<ParamDef>,
    pub body: Body,
    pub frame_size: usize,
    pub as_type: Option<SeqType>,
    pub context_item_absent: bool,
    pub context_item_type: Option<SeqType>,
    pub module: usize,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub template: usize,
    pub pattern: Expr,
    pub priority: f64,
    pub precedence: i32,
    pub order: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ModeDef {
    pub rules: Vec<Rule>,
    pub buckets: HashMap<(u8, Rc<str>), Vec<usize>>,
    pub kind_buckets: HashMap<u8, Vec<usize>>,
    pub generic: Vec<usize>,
    pub on_no_match: String,
    pub on_multiple_match: String,
    pub declared: bool,
    pub typed: Option<String>,
    pub visibility: Option<String>,
}

#[derive(Clone, Debug)]
pub struct UserFunction {
    pub name: QName,
    pub params: Vec<(usize, SeqType)>,
    pub ret: SeqType,
    pub body: Body,
    pub frame_size: usize,
    pub precedence: i32,
    pub cache: bool,
}

#[derive(Clone, Debug)]
pub struct GlobalVar {
    pub name: QName,
    pub value: VarValue,
    pub frame_size: usize,
    pub is_param: bool,
    pub required: bool,
    pub as_type: Option<SeqType>,
    pub precedence: i32,
    pub static_value: Option<Rc<crate::xdm::item::Seq>>,
}

#[derive(Clone, Debug)]
pub struct KeyDef {
    pub pattern: Pattern,
    pub use_expr: Option<Expr>,
    pub body: Option<Body>,
    pub frame_size: usize,
    pub collation: Option<String>,
    pub composite: bool,
}

#[derive(Clone, Debug)]
pub enum AttrSetPart {
    Use(QName),
    Attr(Instr),
}

#[derive(Clone, Debug)]
pub struct AttrSet {
    pub parts: Vec<AttrSetPart>,
    pub frame_size: usize,
}

#[derive(Clone, Debug)]
pub struct Accumulator {
    pub name: QName,
    pub initial: Expr,
    pub rules: Vec<(Pattern, bool, VarValue, usize)>,
    pub frame_size: usize,
    pub as_type: Option<SeqType>,
}

#[derive(Debug, Clone, Default)]
pub struct StripRules {
    /// (name test, strip?, precedence, priority)
    pub rules: Vec<(crate::xdm::types::NameTest, bool, i32, f64)>,
}

pub struct Stylesheet {
    pub templates: Vec<Template>,
    pub named: HashMap<QName, usize>,
    pub modes: HashMap<Option<QName>, ModeDef>,
    pub default_mode: Option<QName>,
    pub functions: Vec<UserFunction>,
    pub fn_index: HashMap<(QName, usize), usize>,
    pub globals: Vec<GlobalVar>,
    pub global_index: HashMap<QName, usize>,
    pub keys: HashMap<QName, Vec<KeyDef>>,
    pub outputs: HashMap<Option<QName>, SerParams>,
    pub decimal_formats: HashMap<String, DecimalFormat>,
    pub strip: StripRules,
    pub attribute_sets: HashMap<QName, AttrSet>,
    pub character_maps: HashMap<QName, HashMap<char, String>>,
    pub accumulators: HashMap<QName, Accumulator>,
    pub base_uri: Option<String>,
    pub namespaces: HashMap<String, String>,
    pub sc: StaticContext,
    pub global_context_item_use: Option<String>,
    pub global_context_item_type: Option<SeqType>,
    pub unnamed_mode_declared: bool,
    pub version: f64,
    pub has_initial_template: bool,
    pub modules: Vec<String>,
    pub module_imports: Vec<Vec<usize>>,
    pub at: Option<AT>,
    /// when the principal module is an xsl:package: named templates eligible as initial templates
    pub public_templates: Option<std::collections::HashSet<QName>>,
}
