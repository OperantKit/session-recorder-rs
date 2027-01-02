//! Import MED-PC data files into OKL v1.
//!
//! [`read_medpc`] reads a file of MED-PC IV or V (FORMAT 1, annotated, or
//! FORMAT 4, stripped with variable identification) into [`MedPcSession`]s, and
//! [`medpc_to_okl`] writes one of them as an OKL v1 log. What the event codes
//! mean is decided by the MSN program that wrote the file; a [`Protocol`]
//! supplies it.

mod parse;
mod to_okl;

pub use parse::{read_medpc, split_code, DeclaredCounts, MedPcFormat, MedPcHeader, MedPcSession};
pub use to_okl::{
    guess_protocol, medpc_codebook, medpc_to_okl, Converted, Protocol, Row, HEAD_ENTRY, HEAD_EXIT,
    PROTOCOLS,
};
