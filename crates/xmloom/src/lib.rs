//! xmloom: XSLT 3.0, XPath 3.1 and Schematron in pure Rust.

pub mod error;
pub mod schematron;
pub mod uri;
pub mod xml;
pub mod xdm;
pub mod xpath;
pub mod xslt;

pub use error::{XError, XResult};
