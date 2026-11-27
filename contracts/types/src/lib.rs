#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::float_arithmetic)]
//! M00 shared value types: money, quantities, unit factors, ids and versions (03-hld-modules M00, 04-lld/00-contracts-db-domain §1).

use std::fmt;

/// Failure of a checked operation on these types (04-lld/01-budgets-common §1: Copy error enum, no heap).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypesError {
    /// The result does not fit in the integer type (04-lld/01-budgets-common §4: no wrap, no panic).
    Overflow,
    /// A unit conversion does not land on a whole 1e-4 of the target unit (FR-39: never round silently).
    Inexact,
    /// A unit factor or rate basis is zero or negative (ADR-007).
    InvalidFactor,
}

impl fmt::Display for TypesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TypesError::Overflow => "integer overflow",
            TypesError::Inexact => "inexact result",
            TypesError::InvalidFactor => "invalid unit factor or basis",
        })
    }
}

impl std::error::Error for TypesError {}

/// Narrows an `i128` intermediate to `i64`, or `Overflow`.
fn narrow(v: i128) -> Result<i64, TypesError> {
    i64::try_from(v).map_err(|_| TypesError::Overflow)
}

/// Exact `num / den` with `den > 0`, or `Inexact` on a remainder.
fn exact_div(num: i128, den: i128) -> Result<i128, TypesError> {
    let q = num.checked_div(den).ok_or(TypesError::Overflow)?;
    let r = num.checked_rem(den).ok_or(TypesError::Overflow)?;
    if r != 0 {
        return Err(TypesError::Inexact);
    }
    Ok(q)
}

/// An amount in whole paise, stored as `bigint` (04-lld/00-contracts-db-domain §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Money(i64);

/// A whole-rupee amount and the round-off line that reaches it (FR-45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rounded {
    /// The amount rounded to a whole multiple of 100 paise (FR-45).
    pub rounded: Money,
    /// `rounded - original`, shown as the round-off line (FR-45).
    pub round_off: Money,
}

impl Money {
    /// Builds an amount from whole paise (04-lld/00-contracts-db-domain §1).
    pub const fn from_paise(paise: i64) -> Money {
        Money(paise)
    }

    /// Returns the amount in whole paise (04-lld/00-contracts-db-domain §1).
    pub const fn paise(self) -> i64 {
        self.0
    }

    /// Adds two amounts, or `Overflow` (04-lld/01-budgets-common §4).
    pub fn checked_add(self, other: Money) -> Result<Money, TypesError> {
        self.0
            .checked_add(other.0)
            .map(Money)
            .ok_or(TypesError::Overflow)
    }

    /// Subtracts an amount, or `Overflow` (04-lld/01-budgets-common §4).
    pub fn checked_sub(self, other: Money) -> Result<Money, TypesError> {
        self.0
            .checked_sub(other.0)
            .map(Money)
            .ok_or(TypesError::Overflow)
    }

    /// Rounds once to whole rupees, 50 paise and above away from zero (FR-45).
    pub fn round_rupee(self) -> Result<Rounded, TypesError> {
        let rem = self.0 % 100;
        let base = self.0.checked_sub(rem).ok_or(TypesError::Overflow)?;
        let rounded = if rem >= 50 {
            base.checked_add(100).ok_or(TypesError::Overflow)?
        } else if rem <= -50 {
            base.checked_sub(100).ok_or(TypesError::Overflow)?
        } else {
            base
        };
        let rounded = Money(rounded);
        let round_off = rounded.checked_sub(self)?;
        Ok(Rounded { rounded, round_off })
    }
}

/// A unit's `to_gram` in 1e-4 g, read from the `unit` table, never hardcoded (ADR-007, 04-lld/00-contracts-db-domain §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnitFactor(i64);

impl UnitFactor {
    /// Builds a factor from `unit.to_gram`, or `InvalidFactor` if `<= 0` (ADR-007).
    pub fn new(to_gram_e4: i64) -> Result<UnitFactor, TypesError> {
        if to_gram_e4 <= 0 {
            return Err(TypesError::InvalidFactor);
        }
        Ok(UnitFactor(to_gram_e4))
    }

    /// Returns the factor in 1e-4 g per unit (ADR-007).
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A quantity in 1e-4 of a unit, stored as `bigint` (04-lld/00-contracts-db-domain §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Qty(i64);

impl Qty {
    /// Builds a quantity from a count of 1e-4 units (04-lld/00-contracts-db-domain §1).
    pub const fn from_e4(e4: i64) -> Qty {
        Qty(e4)
    }

    /// Returns the quantity as a count of 1e-4 units (04-lld/00-contracts-db-domain §1).
    pub const fn e4(self) -> i64 {
        self.0
    }

    /// Adds two quantities, or `Overflow` (04-lld/01-budgets-common §4).
    pub fn checked_add(self, other: Qty) -> Result<Qty, TypesError> {
        self.0
            .checked_add(other.0)
            .map(Qty)
            .ok_or(TypesError::Overflow)
    }

    /// Subtracts a quantity, or `Overflow` (04-lld/01-budgets-common §4).
    pub fn checked_sub(self, other: Qty) -> Result<Qty, TypesError> {
        self.0
            .checked_sub(other.0)
            .map(Qty)
            .ok_or(TypesError::Overflow)
    }

    /// Converts exactly between units, `Inexact` on a remainder, no heap (FR-39, 04-lld/01-budgets-common §1).
    pub fn convert(self, from: UnitFactor, to: UnitFactor) -> Result<Qty, TypesError> {
        let num = i128::from(self.0)
            .checked_mul(i128::from(from.0))
            .ok_or(TypesError::Overflow)?;
        let q = exact_div(num, i128::from(to.0))?;
        narrow(q).map(Qty)
    }
}

/// An exact amount of `numer / denom` paise, in lowest terms with `denom > 0`; sub-paise is kept, never rounded (FR-77, FR-45).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExactMoney {
    numer: i128,
    denom: i128,
}

/// Greatest common divisor of `|a|` and `b`, for `b > 0`.
fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    // a <= the original b, which came from an i128.
    i128::try_from(a).unwrap_or(1)
}

impl ExactMoney {
    /// Returns the numerator in paise (FR-77).
    pub const fn numer(self) -> i128 {
        self.numer
    }

    /// Returns the positive denominator (FR-77).
    pub const fn denom(self) -> i128 {
        self.denom
    }

    /// Rounds once to whole rupees, 50 paise and above away from zero, or `Overflow` (FR-45).
    pub fn round_rupee(self) -> Result<Money, TypesError> {
        let step = self.denom.checked_mul(100).ok_or(TypesError::Overflow)?;
        let q = self.numer.checked_div(step).ok_or(TypesError::Overflow)?;
        let r = self.numer.checked_rem(step).ok_or(TypesError::Overflow)?;
        let twice = r
            .unsigned_abs()
            .checked_mul(2)
            .ok_or(TypesError::Overflow)?;
        let rupees = if twice >= step.unsigned_abs() {
            q.checked_add(self.numer.signum())
                .ok_or(TypesError::Overflow)?
        } else {
            q
        };
        let paise = rupees.checked_mul(100).ok_or(TypesError::Overflow)?;
        narrow(paise).map(Money)
    }
}

/// Exact value of `qty` at `rate` paise per `basis` (same unit), sub-paise kept; `Overflow` past i64 paise (FR-77).
pub fn value_at_rate(qty: Qty, rate: Money, basis: Qty) -> Result<ExactMoney, TypesError> {
    if basis.0 <= 0 {
        return Err(TypesError::InvalidFactor);
    }
    let num = i128::from(qty.0)
        .checked_mul(i128::from(rate.0))
        .ok_or(TypesError::Overflow)?;
    let den = i128::from(basis.0);
    let whole = num.checked_div(den).ok_or(TypesError::Overflow)?;
    narrow(whole)?;
    let g = gcd(num, den);
    Ok(ExactMoney {
        numer: num.checked_div(g).ok_or(TypesError::Overflow)?,
        denom: den.checked_div(g).ok_or(TypesError::Overflow)?,
    })
}

macro_rules! id_types {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(i64);

        impl $name {
            /// Wraps a raw `bigint` id (04-lld/00-contracts-db-domain §1).
            pub const fn new(id: i64) -> $name {
                $name(id)
            }

            /// Returns the raw `bigint` id (04-lld/00-contracts-db-domain §1).
            pub const fn get(self) -> i64 {
                self.0
            }
        }
    )*};
}

id_types! {
    /// Id of a `commodity` row (04-lld/00-contracts-db-domain §2).
    CommodityId;
    /// Id of a `legal_entity` row (04-lld/00-contracts-db-domain §2).
    LegalEntityId;
    /// Id of a `party` row (04-lld/00-contracts-db-domain §2).
    PartyId;
    /// Id of a `trade` row (04-lld/00-contracts-db-domain §3).
    TradeId;
    /// Id of a `receipt` row (04-lld/00-contracts-db-domain §3).
    ReceiptId;
    /// Id of a `bar` row (04-lld/00-contracts-db-domain §3).
    BarId;
    /// Id of an `allocation` row (04-lld/00-contracts-db-domain §3).
    AllocationId;
    /// Id of an `excess_entry` row (04-lld/00-contracts-db-domain §3).
    ExcessEntryId;
    /// Id of a `doc` row (04-lld/00-contracts-db-domain §4).
    DocId;
    /// Id of a `doc_version` row (04-lld/00-contracts-db-domain §4).
    DocVersionId;
    /// Id of a `series` row (04-lld/00-contracts-db-domain §4).
    SeriesId;
    /// Id of a `vault` row (04-lld/00-contracts-db-domain §4).
    VaultId;
    /// Id of an `issuer` row (04-lld/00-contracts-db-domain §4).
    IssuerId;
    /// Id of a `template` row (04-lld/00-contracts-db-domain §4).
    TemplateId;
    /// Id of an `ask` row (04-lld/00-contracts-db-domain §5).
    AskId;
    /// Id of an `outbox` row (04-lld/00-contracts-db-ledger §1).
    OutboxId;
    /// Sequence number `event.seq` (04-lld/00-contracts-db-ledger §1).
    EventSeq;
}

/// Optimistic-lock row version, `version int not null default 1` (04-lld/00-contracts-db-domain §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(i32);

impl Version {
    /// The version of a newly inserted row (04-lld/00-contracts-db-domain §1).
    pub const INITIAL: Version = Version(1);

    /// Wraps a raw `version` value (04-lld/00-contracts-db-domain §1).
    pub const fn new(v: i32) -> Version {
        Version(v)
    }

    /// Returns the raw `version` value (04-lld/00-contracts-db-domain §1).
    pub const fn get(self) -> i32 {
        self.0
    }

    /// The version after one update, or `Overflow` at `i32::MAX` (04-lld/00-contracts-db-domain §1).
    pub fn next(self) -> Result<Version, TypesError> {
        self.0
            .checked_add(1)
            .map(Version)
            .ok_or(TypesError::Overflow)
    }
}
