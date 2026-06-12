//! Exact rational numbers for time bases and frame rates.
//!
//! **Rule:** keep `pts`/`dts` as `i64` counts in a stream's `time_base`.
//! Convert to `f64` seconds *only* at display/sync boundaries — never store
//! time as float inside the pipeline (rounding + drift).

use std::cmp::Ordering;
use std::fmt;

/// An exact rational number `num / den`.
///
/// Equality and ordering compare by **value** (cross-multiplied), so
/// `2/4 == 1/2`. Use [`Rational::same_repr`] to compare the literal num/den.
#[derive(Clone, Copy)]
pub struct Rational {
    /// Numerator.
    pub num: i64,
    /// Denominator (kept non-zero; see [`Rational::new`]).
    pub den: i64,
}

impl Rational {
    /// The "no time base" / zero value.
    pub const ZERO: Rational = Rational { num: 0, den: 1 };

    /// Create a rational. `den` of 0 is clamped to 1 to avoid div-by-zero panics;
    /// callers that care should validate input first.
    pub const fn new(num: i64, den: i64) -> Self {
        let den = if den == 0 { 1 } else { den };
        Rational { num, den }
    }

    /// A common video time base helper, e.g. `time_base(1, 90_000)` for MPEG-TS.
    pub const fn time_base(num: i64, den: i64) -> Self {
        Rational::new(num, den)
    }

    /// Value as `f64` (use only at boundaries).
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Reduce to lowest terms with a normalised (non-negative) denominator.
    pub fn reduced(self) -> Self {
        let mut n = self.num;
        let mut d = self.den;
        if d < 0 {
            n = -n;
            d = -d;
        }
        let g = gcd(n.unsigned_abs(), d.unsigned_abs()) as i64;
        if g > 1 {
            Rational::new(n / g, d / g)
        } else {
            Rational::new(n, d)
        }
    }

    /// Reciprocal (`den / num`). Useful to flip frame-rate ↔ time-base.
    pub fn inverse(self) -> Self {
        Rational::new(self.den, self.num)
    }

    /// Rescale a timestamp `value` expressed in `self` time base into `target`
    /// time base, using 128-bit intermediate math to avoid overflow.
    ///
    /// `new_ts = value * (self.num/self.den) * (target.den/target.num)`
    pub fn rescale(self, value: i64, target: Rational) -> i64 {
        let a = self.num as i128 * target.den as i128;
        let b = self.den as i128 * target.num as i128;
        if b == 0 {
            return 0;
        }
        // round to nearest, ties away from zero
        let num = value as i128 * a;
        let half = b / 2;
        let rounded = if (num >= 0) == (b > 0) {
            (num + half) / b
        } else {
            (num - half) / b
        };
        rounded as i64
    }
}

impl Rational {
    /// True if both rationals have the *exact same* numerator and denominator
    /// (literal representation), unlike `==` which compares by value.
    pub fn same_repr(self, other: Rational) -> bool {
        self.num == other.num && self.den == other.den
    }
}

impl PartialEq for Rational {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Rational {}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        // Cross-multiply with i128 to compare exactly without floats.
        // Normalise sign of denominators first.
        let (an, ad) = norm_sign(self.num, self.den);
        let (bn, bd) = norm_sign(other.num, other.den);
        (an as i128 * bd as i128).cmp(&(bn as i128 * ad as i128))
    }
}

impl fmt::Debug for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

fn norm_sign(n: i64, d: i64) -> (i64, i64) {
    if d < 0 {
        (-n, -d)
    } else {
        (n, d)
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a.max(1)
}

/// Free helper: rescale `value` from `from` to `to` time base.
pub fn rescale_ts(value: i64, from: Rational, to: Rational) -> i64 {
    from.rescale(value, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduce_works() {
        assert_eq!(Rational::new(1000, 2000).reduced(), Rational::new(1, 2));
        assert_eq!(Rational::new(-2, -4).reduced(), Rational::new(1, 2));
    }

    #[test]
    fn rescale_90k_to_ms() {
        // 1 second at 90kHz -> 1000 ms
        let tb = Rational::new(1, 90_000);
        let ms = Rational::new(1, 1000);
        assert_eq!(tb.rescale(90_000, ms), 1000);
    }

    #[test]
    fn rescale_rounds_to_nearest() {
        let from = Rational::new(1, 30); // 30 fps frames
        let to = Rational::new(1, 1000); // ms
                                         // frame 1 -> 33.33ms -> 33
        assert_eq!(from.rescale(1, to), 33);
    }

    #[test]
    fn ordering_exact() {
        assert!(Rational::new(1, 3) < Rational::new(1, 2));
        assert!(Rational::new(2, 4) == Rational::new(1, 2));
        assert!(Rational::new(-1, 2) < Rational::new(0, 1));
    }
}
