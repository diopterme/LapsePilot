//! 숫자 반올림.

/// 소수 `digits`자리로 반올림 (절반은 0에서 먼 쪽).
pub fn round_to(x: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (x * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 소수_자리에서_반올림한다() {
        assert_eq!(round_to(20.04, 1), 20.0);
        assert_eq!(round_to(2.5, 0), 3.0);
        assert_eq!(round_to(1.23456, 3), 1.235);
        assert_eq!(round_to(-0.125, 2), -0.13);
    }
}
