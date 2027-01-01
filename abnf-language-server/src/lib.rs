//! Language server for ABNF: RFC 5234, RFC 7405, and the list operator of RFC 9110.

pub mod core_rules;
pub mod document;
pub mod features;
pub mod syntax;

mod server;

pub use server::run;
