//! CR-036 `package_qty` stamp (04-lld/11-delta-v057-data.md §1): each new allocation carries the
//! commodity's package size as the snapshot read it, so a later Settings change does not rewrite
//! booked kg. No I/O: the value comes from [`BarMeta::commodity_package_qty`] only.

use toolaah_ports::{Error, ErrorCode};

use super::store::{BarMeta, NewAllocation};

/// Sets each row's `package_qty` to the `commodity_package_qty` of its bar's [`BarMeta`].
pub(super) fn stamp(rows: &mut [NewAllocation], bars: &[BarMeta]) -> Result<(), Error> {
    for row in rows.iter_mut() {
        let Some(meta) = bars.iter().find(|m| m.bar_id == row.bar_id) else {
            return Err(Error::new(
                ErrorCode::Internal,
                "no bar metadata to stamp package_qty",
            ));
        };
        row.package_qty = meta.commodity_package_qty;
    }
    Ok(())
}
