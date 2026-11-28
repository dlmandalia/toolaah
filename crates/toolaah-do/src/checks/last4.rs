//! Collector Aadhaar last-4 (FR-90): exactly 4 digits, never more.

use std::fmt::{self, Write};

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// Last 4 digits of the collector's Aadhaar, as ASCII. Nothing here can hold more than 4 digits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AadhaarLast4([u8; 4]);

impl AadhaarLast4 {
    /// Accepts exactly 4 ASCII digits; anything else is `VALIDATION` on `collector`. The error
    /// never echoes the input.
    pub fn parse(s: &str) -> Result<AadhaarLast4, Error> {
        match <[u8; 4]>::try_from(s.as_bytes()) {
            Ok(b) if b.iter().all(u8::is_ascii_digit) => Ok(AadhaarLast4(b)),
            _ => {
                let mut err = Error::new(
                    ErrorCode::Validation,
                    "collector must be Aadhaar last four digits",
                );
                err.fields
                    .push(FieldErr::new("collector", "aadhaar_last4_format"));
                Err(err)
            }
        }
    }
}

impl fmt::Debug for AadhaarLast4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AadhaarLast4(\"")?;
        for b in self.0 {
            f.write_char(char::from(b))?;
        }
        f.write_str("\")")
    }
}
