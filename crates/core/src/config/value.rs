//! Field value checks (SDS §5.5).

use super::{FieldType, FieldValue, RawValue, Violation};
use crate::diag::Located;

pub(super) fn check(ty: &FieldType, raw: &Located<RawValue>) -> Result<FieldValue, Violation> {
    let _ = (ty, raw);
    todo!("§5.5 FieldType::check")
}
