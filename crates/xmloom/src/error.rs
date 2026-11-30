use crate::xdm::item::Item;
use crate::xml::tree::QName;
use std::fmt;

pub const ERR_NS: &str = "http://www.w3.org/2005/xqt-errors";

#[derive(Clone)]
pub struct XError {
    pub code: QName,
    pub msg: String,
    pub value: Option<Vec<Item>>,
    /// location hint (e.g. stylesheet module/line)
    pub location: Option<String>,
}

impl XError {
    pub fn new(code: &str, msg: impl Into<String>) -> XError {
        XError {
            code: QName::new(Some("err"), Some(ERR_NS), code),
            msg: msg.into(),
            value: None,
            location: None,
        }
    }
    pub fn with_qname(code: QName, msg: impl Into<String>) -> XError {
        XError {
            code,
            msg: msg.into(),
            value: None,
            location: None,
        }
    }
    pub fn code_str(&self) -> &str {
        &self.code.local
    }
    pub fn is(&self, code: &str) -> bool {
        &*self.code.local == code && self.code.ns_str() == ERR_NS
    }
}

impl fmt::Debug for XError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.code.local, self.msg)
    }
}
impl fmt::Display for XError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(l) = &self.location {
            write!(f, "{} {}: {}", l, self.code.local, self.msg)
        } else {
            write!(f, "{}: {}", self.code.local, self.msg)
        }
    }
}
impl std::error::Error for XError {}

pub type XResult<T> = Result<T, XError>;

pub fn err<T>(code: &str, msg: impl Into<String>) -> XResult<T> {
    Err(XError::new(code, msg))
}

#[macro_export]
macro_rules! xerr {
    ($code:expr, $($arg:tt)*) => {
        Err($crate::error::XError::new($code, format!($($arg)*)))
    };
}
