//! xmloom: XSLT 3.0, XPath 3.1 and Schematron in pure Rust.
#![allow(
    clippy::should_implement_trait,
    clippy::type_complexity,
    clippy::large_enum_variant,
    clippy::mutable_key_type,
    clippy::if_same_then_else,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::never_loop,
    clippy::match_like_matches_macro,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::new_without_default,
    clippy::only_used_in_recursion,
    clippy::manual_strip,
    clippy::redundant_guards,
    clippy::while_let_loop,
    clippy::needless_range_loop
)]

pub mod error;
pub mod schematron;
pub mod uri;
pub mod xdm;
pub mod xml;
pub mod xpath;
pub mod xslt;

pub use error::{XError, XResult};
