use crate::error::*;
use crate::xdm::item::*;
use crate::xml::tree::QName;
use crate::xpath::eval::Ctx;
use crate::xpath::format::DecimalFormat;
use crate::xpath::func::Function;
use std::rc::Rc;

#[derive(Default)]
pub struct XsltState {}

pub fn eval_global(_c: &mut Ctx, idx: usize) -> XResult<Rc<Seq>> {
    Err(XError::new("XPDY0002", format!("Global variable {} has no value", idx)))
}
pub fn call_user_function(_c: &mut Ctx, _i: usize, _args: Vec<Seq>) -> XResult<Seq> {
    Err(XError::new("XPST0017", "No stylesheet functions"))
}
pub fn user_function_item(_c: &mut Ctx, _i: usize) -> XResult<Function> {
    Err(XError::new("XPST0017", "No stylesheet functions"))
}
pub fn lookup_user_function(_c: &Ctx, _q: &QName, _arity: usize) -> Option<usize> {
    None
}
pub fn eval_xslt_expr(_c: &mut Ctx, _i: usize) -> XResult<Seq> {
    Err(XError::new("XTDE0000", "XSLT not available"))
}
pub fn decimal_format(c: &Ctx, name: Option<&str>) -> XResult<DecimalFormat> {
    let key = match name {
        None => String::new(),
        Some(n) => {
            let n = n.trim();
            if let Some(rest) = n.strip_prefix("Q{") {
                let e = rest.find('}').ok_or_else(|| XError::new("FODF1280", "Invalid EQName"))?;
                format!("Q{{{}}}{}", &rest[..e], &rest[e + 1..])
            } else if let Some(i) = n.find(':') {
                let ns = c.env.namespaces.borrow().get(&n[..i]).cloned().ok_or_else(|| XError::new("FODF1280", format!("Undeclared prefix in decimal format name '{}'", n)))?;
                format!("Q{{{}}}{}", ns, &n[i + 1..])
            } else {
                if !crate::xml::parser::is_ncname(n) {
                    return Err(XError::new("FODF1280", format!("Invalid decimal format name '{}'", n)));
                }
                format!("Q{{}}{}", n)
            }
        }
    };
    if let Some(df) = c.env.decimal_formats.borrow().get(&key) {
        return Ok(df.clone());
    }
    if key.is_empty() {
        return Ok(DecimalFormat::default());
    }
    Err(XError::new("FODF1280", format!("Unknown decimal format '{}'", name.unwrap_or(""))))
}
pub fn fn_transform(_c: &mut Ctx, _o: &Item) -> XResult<Seq> {
    Err(XError::new("FOXT0001", "fn:transform is not supported"))
}
