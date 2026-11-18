//! Errors returned by domain APIs, one variant per failure.

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    CctOutOfRange,
}
