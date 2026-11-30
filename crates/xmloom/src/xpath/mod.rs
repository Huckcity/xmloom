pub mod ast;
pub mod eval;
pub mod format;
pub mod func;
pub mod lib;
pub mod lib_dt;
pub mod lib_hof;
pub mod lib_misc;
pub mod lib_str;
pub mod parser;
pub mod regex;

use crate::error::XResult;
use crate::xdm::item::{Item, Seq};
use std::rc::Rc;

/// A compiled XPath expression with its frame size.
pub struct XPath {
    pub expr: ast::Expr,
    pub frame_size: usize,
}

impl XPath {
    pub fn compile(src: &str, sc: &parser::StaticContext) -> XResult<XPath> {
        let mut scope = parser::VarScope::new();
        let expr = parser::parse_xpath(src, sc, &mut scope)?;
        Ok(XPath {
            expr,
            frame_size: scope.frame_size(),
        })
    }
    pub fn evaluate(&self, ctx: &mut eval::Ctx, context: Option<Item>) -> XResult<Seq> {
        ctx.set_frame_size(self.frame_size);
        ctx.focus = context.map(|i| eval::Focus {
            item: i,
            pos: 1,
            size: 1,
        });
        ctx.eval(&self.expr)
    }
}

/// Evaluate an XPath expression against an optional context item with default settings.
pub fn evaluate(src: &str, context: Option<Item>) -> XResult<Seq> {
    let sc = parser::StaticContext::default();
    let xp = XPath::compile(src, &sc)?;
    let env = Rc::new(eval::DynEnv::new());
    let mut ctx = eval::Ctx::new(env);
    xp.evaluate(&mut ctx, context)
}
