//! Typed EVM token reads. Use [Reader] for one node, or [Pool] to handle
//! failover and race multiple endpoints at a common block height.
//!
//! [Reader::info] fetches basic metadata. [Reader::overview] also reports
//! runtime code size and probes common ERC-20 extensions. Check
//! [Overview::incomplete] for RPC failures during those extra reads.
//!
//! ```no_run
//! use evm_glance::{Pool, Strategy, chain, resolve};
//!
//! # #[tokio::main]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let eth = chain(1).unwrap();
//! let pool = Pool::new(&[eth.rpc_url], Some(eth.id), Strategy::Fallback)?;
//! let at = pool.snapshot(None).await?;
//! let weth = resolve(at.chain_id, "weth")?;
//! let info = at.run(async |rpc, block| rpc.info(weth, block).await).await?;
//! println!("{:?} at block {}", info.symbol, at.block);
//! # Ok(())
//! # }
//! ```
mod pool;
mod reader;
mod registry;

pub use alloy::primitives::{Address, U256};
pub use pool::*;
pub use reader::*;
pub use registry::*;

/// The input did not identify a known token on the requested network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("expected a 20-byte hexadecimal contract address")]
    InvalidAddress,
    #[error("unknown token on chain {0}")]
    UnknownToken(u64),
}

/// Parse a contract address or look up an alias strictly on `chain_id`.
pub fn resolve(chain_id: u64, input: &str) -> Result<Address, ResolveError> {
    let input = input.trim();
    if input.starts_with("0x") || input.starts_with("0X") || input.len() == 40 {
        return input.parse().map_err(|_| ResolveError::InvalidAddress);
    }
    token(chain_id, input)
        .map(|t| t.address)
        .ok_or(ResolveError::UnknownToken(chain_id))
}

/// Exact decimal rendering for all uint8 precisions. Inserting a decimal
/// point avoids both floating-point rounding and 10^decimals overflowing
/// a uint256 for precisions above 77.
pub fn format_amount(amount: U256, decimals: u8) -> String {
    if decimals == 0 || amount.is_zero() {
        return amount.to_string();
    }
    let places = usize::from(decimals);
    let digits = amount.to_string();
    let mut padded = format!("{digits:0>width$}", width = places + 1);
    padded.insert(padded.len() - places, '.');
    padded
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_local_to_a_chain() {
        let addr = resolve(1, "WETH").unwrap();
        assert_eq!(resolve(1, &addr.to_string()), Ok(addr));
        assert_eq!(resolve(1, "WBnB"), Err(ResolveError::UnknownToken(1)));
        assert_eq!(resolve(1, "0xabc"), Err(ResolveError::InvalidAddress));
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
