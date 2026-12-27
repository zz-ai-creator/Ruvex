use super::Scalar;
#[inline]
pub fn nullish(value: Scalar<'_>) -> bool {
    matches!(value, Scalar::Null | Scalar::Undefined)
}

#[inline]
pub fn number(value: Scalar<'_>) -> Option<f64> {
    match value {
        Scalar::Number(n) => Some(n),
        _ => None,
    }
}
