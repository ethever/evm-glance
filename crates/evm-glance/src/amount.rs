//! Lossless display of unsigned on-chain amounts.

use std::{fmt, str::FromStr};

use crate::U256;

/// How to display an on-chain integer. [AmountFormat::Auto] and
/// [AmountFormat::Token] use the contract's decimal precision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AmountFormat {
    /// `default` fixes the exponent to `decimals()` when available,
    /// falling back to [AmountFormat::Scientific] otherwise.
    #[default]
    Auto,
    /// `e*` normalizes nonzero amounts to one digit before the decimal
    /// point, retaining every significant digit. Zero displays as `0`.
    Scientific,
    /// `eN` fixes the exponent to N. The coefficient may be less than 1
    /// or at least 10, so that coefficient × 10^N always equals the input.
    Exponent(u8),
    /// `token` displays the value in whole-token units using `decimals()`.
    Token,
    /// `raw` displays the base-unit integer in plain decimal notation.
    Raw,
}

/// An invalid format selector or unavailable token precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AmountFormatError {
    #[error("expected default, e*, e0 through e255, token, or raw")]
    InvalidFormat,
    #[error("token decimals unavailable, use e*, a fixed exponent, or raw")]
    MissingDecimals,
}

impl FromStr for AmountFormat {
    type Err = AmountFormatError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "default" => Ok(Self::Auto),
            "e*" => Ok(Self::Scientific),
            "token" => Ok(Self::Token),
            "raw" => Ok(Self::Raw),
            _ => input
                .strip_prefix('e')
                // Unsigned integer parsing also accepts a leading plus sign.
                .filter(|digits| digits.bytes().all(|d| d.is_ascii_digit()))
                .and_then(|digits| digits.parse().ok())
                .map(Self::Exponent)
                .ok_or(AmountFormatError::InvalidFormat),
        }
    }
}

impl fmt::Display for AmountFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("default"),
            Self::Scientific => f.write_str("e*"),
            Self::Exponent(n) => write!(f, "e{n}"),
            Self::Token => f.write_str("token"),
            Self::Raw => f.write_str("raw"),
        }
    }
}

impl AmountFormat {
    /// Render an amount exactly. For example, `12500000` displays as
    /// `12.5e6` by default with six decimals and as `1.25e7` if the
    /// precision is unknown. Explicit `e*` and `eN` ignore token precision.
    /// Token mode returns [AmountFormatError::MissingDecimals] if it is unknown.
    pub fn format(self, amount: U256, decimals: Option<u8>) -> Result<String, AmountFormatError> {
        match self {
            Self::Auto => decimals
                .map_or(Self::Scientific, Self::Exponent)
                .format(amount, decimals),
            Self::Scientific if !amount.is_zero() => {
                let digits = amount.to_string();
                // Count digits before removing trailing zeros, so 1000 is 1e3.
                let exponent = digits.len() - 1;
                let coefficient = scale_digits(digits, exponent);
                Ok(format!("{coefficient}e{exponent}"))
            }
            Self::Exponent(n) => Ok(format!("{}e{n}", format_amount(amount, n))),
            Self::Token => decimals
                .map(|n| format_amount(amount, n))
                .ok_or(AmountFormatError::MissingDecimals),
            Self::Raw | Self::Scientific => Ok(amount.to_string()),
        }
    }
}

/// Exact token-unit decimal rendering for all uint8 precisions.
pub fn format_amount(amount: U256, decimals: u8) -> String {
    scale_digits(amount.to_string(), usize::from(decimals))
}

// Insert the decimal point in the integer's base-10 digits. This avoids
// floating-point rounding and computing 10^places, which overflows U256
// above 77. Only zeros to the right of the decimal point can be discarded.
fn scale_digits(mut digits: String, places: usize) -> String {
    if places == 0 || digits == "0" {
        return digits;
    }
    if digits.len() <= places {
        digits = format!("{digits:0>width$}", width = places + 1);
    }
    digits.insert(digits.len() - places, '.');
    digits.truncate(digits.trim_end_matches('0').trim_end_matches('.').len());
    digits
}

#[cfg(test)]
mod tests {
    use super::{AmountFormat::*, *};

    #[test]
    fn selectors_parse_and_display_canonically() {
        assert_eq!(AmountFormat::default(), Auto);
        assert_eq!("default".parse(), Ok(Auto));
        assert_eq!("e*".parse(), Ok(Scientific));
        assert_eq!("e06".parse(), Ok(Exponent(6)));
        for selector in ["default", "e*", "e0", "e6", "e18", "e255", "token", "raw"] {
            let parsed: AmountFormat = selector.parse().unwrap();
            assert_eq!(parsed.to_string(), selector);
        }
        for invalid in [
            "", "e", "e-1", "e+1", "e1.0", "e256", "1e18", "e**", "wei", "auto",
        ] {
            assert_eq!(
                invalid.parse::<AmountFormat>(),
                Err(AmountFormatError::InvalidFormat),
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn default_uses_token_precision_unless_overridden() {
        let amount = U256::from(1_088_924_000_000_000_000_000u128);
        let decimals = Some(18);
        assert_eq!(Auto.format(amount, decimals).unwrap(), "1088.924e18");
        assert_eq!(Auto.format(amount, None).unwrap(), "1.088924e21");
        assert_eq!(Scientific.format(amount, decimals).unwrap(), "1.088924e21");
        assert_eq!(Exponent(15).format(amount, decimals).unwrap(), "1088924e15");
        assert_eq!(Auto.format(U256::ZERO, decimals).unwrap(), "0e18");
        assert_eq!(Auto.format(U256::ZERO, None).unwrap(), "0");
        assert_eq!(Auto.format(U256::from(120), Some(0)).unwrap(), "120e0");
    }

    #[test]
    fn scientific_normalizes_the_raw_integer_without_rounding() {
        for (amount, display) in [
            (0, "0"),
            (1, "1e0"),
            (1000, "1e3"),
            (10100, "1.01e4"),
            (1_000_000_000_000_000_000u64, "1e18"),
            (1_233_293_000_000_000_000, "1.233293e18"),
            (1_000_000_000_000_000_001, "1.000000000000000001e18"),
        ] {
            let amount = U256::from(amount);
            assert_eq!(Scientific.format(amount, None).unwrap(), display);
            assert_eq!(Scientific.format(amount, Some(18)).unwrap(), display);
        }
        assert_eq!(
            Scientific.format(U256::MAX, None).unwrap(),
            "1.15792089237316195423570985008687907853269984665640564039457584007913129639935e77"
        );
    }

    #[test]
    fn fixed_exponents_keep_the_requested_scale() {
        let fixed = Exponent(18);
        assert_eq!(fixed.format(U256::ZERO, None).unwrap(), "0e18");
        assert_eq!(Exponent(0).format(U256::from(120), None).unwrap(), "120e0");
        assert_eq!(
            fixed.format(U256::from(1), Some(6)).unwrap(),
            "0.000000000000000001e18"
        );
        let large = U256::from(1_000_000_000_000_000_000_000u128);
        assert_eq!(fixed.format(large, None).unwrap(), "1000e18");
        assert_eq!(
            Exponent(255).format(U256::from(1), None).unwrap(),
            format!("0.{}1e255", "0".repeat(254))
        );
    }

    #[test]
    fn only_token_units_require_decimals() {
        let amount = U256::from(1_250_000);
        assert_eq!(Token.format(amount, Some(6)).unwrap(), "1.25");
        assert_eq!(
            Token.format(amount, None),
            Err(AmountFormatError::MissingDecimals)
        );
        assert_eq!(Raw.format(amount, None).unwrap(), "1250000");
        assert_eq!(Raw.format(amount, Some(6)).unwrap(), "1250000");
    }

    #[test]
    fn all_exponents_preserve_the_original_integer() {
        for amount in [U256::ZERO, U256::from(1), U256::from(10100), U256::MAX] {
            for decimals in std::iter::once(None).chain((0..=255).map(Some)) {
                let mode = decimals.map_or(Scientific, Exponent);
                let text = mode.format(amount, None).unwrap();
                assert_eq!(Auto.format(amount, decimals).unwrap(), text);
                let (coefficient, exponent) = text.split_once('e').unwrap_or((&text, "0"));
                let (whole, fraction) = coefficient.split_once('.').unwrap_or((coefficient, ""));
                // Restore omitted fractional zeros without constructing 10^exponent.
                let zeros = exponent.parse::<usize>().unwrap() - fraction.len();
                let digits = format!("{whole}{fraction}{}", "0".repeat(zeros));
                assert_eq!(digits.parse::<U256>().unwrap(), amount, "{text}");
            }
        }
    }

    #[test]
    fn amounts_never_round_or_overflow() {
        assert_eq!(format_amount(U256::ZERO, 18), "0");
        assert_eq!(format_amount(U256::from(10100), 4), "1.01");
        assert_eq!(format_amount(U256::from(10000), 2), "100");
        assert_eq!(format_amount(U256::from(1), 6), "0.000001");
        assert_eq!(format_amount(U256::MAX, 0), U256::MAX.to_string());
        assert_eq!(
            format_amount(U256::from(1), 255),
            format!("0.{}1", "0".repeat(254))
        );
    }
}
