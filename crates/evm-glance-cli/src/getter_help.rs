//! Offline documentation for the canonical getter names in Template::getters.
use crate::template::Template;

pub(crate) struct GetterHelp {
    pub returns: &'static str,
    pub description: &'static str,
    pub signature: &'static str,
}

// Reuse the scalar type in both the compact listing and the full signature.
macro_rules! scalar {
    ($call:literal, $returns:literal, $description:expr) => {
        (
            $returns,
            $description,
            concat!($call, " returns (", $returns, ")"),
        )
    };
}

/// The caller resolves the template and canonical name before asking for help.
/// Virtual fields describe their source rather than inventing ABI methods.
pub(crate) fn help(template: Template, getter: &str) -> GetterHelp {
    use Template::*;

    let (returns, description, signature) = match (template, getter) {
        (Auto, "info") => (
            "overview",
            "Token metadata and detection",
            "Combined from contract code, token metadata and interface probes",
        ),
        (Erc20, "info") => (
            "overview",
            "ERC-20 token overview",
            "Combined from name(), symbol(), decimals() and totalSupply()",
        ),
        (Erc721, "info") => (
            "overview",
            "ERC-721 collection overview",
            "Combined from name(), symbol() and optional totalSupply()",
        ),
        (Erc1155, "info") => (
            "overview",
            "ERC-1155 collection overview",
            "Combined from contract code and optional name() and symbol()",
        ),
        (UniswapV2, "info") => (
            "overview",
            "Pair reserves and LP token",
            "Combined from pair state, LP token and underlying token reads",
        ),
        (UniswapV3, "info") => (
            "overview",
            "Pool state and token balances",
            "Combined from pool configuration, slot0(), liquidity, fees and token reads",
        ),
        (_, "address") => (
            "address",
            "Resolved contract address",
            "Resolved from TARGET and the selected chain without a contract call",
        ),

        // The V2 pair is itself an ERC-20 contract. Its token getters refer
        // to LP units, independently of the two underlying reserve assets.
        (_, "name") => scalar!(
            "name()",
            "string",
            match template {
                UniswapV2 => "LP token name",
                Erc721 | Erc1155 => "Optional collection name",
                _ => "Optional token name",
            }
        ),
        (_, "symbol") => scalar!(
            "symbol()",
            "string",
            match template {
                UniswapV2 => "LP token symbol",
                Erc721 | Erc1155 => "Optional collection symbol",
                _ => "Optional token symbol",
            }
        ),
        (_, "decimals") => scalar!(
            "decimals()",
            "uint8",
            match template {
                UniswapV2 => "LP token decimal places",
                _ => "Optional token decimal places",
            }
        ),
        (_, "totalSupply") => scalar!(
            "totalSupply()",
            "uint256",
            match template {
                UniswapV2 => "Total LP token supply",
                Erc721 => "NFT count (optional enumeration)",
                _ => "Total token supply",
            }
        ),
        (Auto, "balanceOf") => (
            "uint256",
            "Owner balance, optionally by ID",
            "balanceOf(address owner) returns (uint256) or balanceOf(address owner, uint256 id) returns (uint256)",
        ),
        (Erc1155, "balanceOf") => scalar!(
            "balanceOf(address owner, uint256 id)",
            "uint256",
            "Owner balance for one token ID"
        ),
        (_, "balanceOf") => scalar!(
            "balanceOf(address owner)",
            "uint256",
            match template {
                UniswapV2 => "Owner's LP token balance",
                Erc721 => "Number of NFTs held by owner",
                _ => "Owner's token balance",
            }
        ),
        (_, "allowance") => scalar!(
            "allowance(address owner, address spender)",
            "uint256",
            match template {
                UniswapV2 => "Remaining LP token allowance",
                _ => "Remaining token allowance",
            }
        ),
        (_, "ownerOf") => scalar!(
            "ownerOf(uint256 id)",
            "address",
            "Owner of an ERC-721 token"
        ),
        (_, "tokenURI") => scalar!(
            "tokenURI(uint256 id)",
            "string",
            "Optional ERC-721 metadata URI"
        ),
        (_, "uri") => scalar!(
            "uri(uint256 id)",
            "string",
            "ERC-1155 URI with {id} preserved"
        ),

        (_, "factory") => scalar!("factory()", "address", "Factory contract address"),
        (_, "token0") => scalar!("token0()", "address", "First underlying token address"),
        (_, "token1") => scalar!("token1()", "address", "Second underlying token address"),

        (UniswapV2, "getReserves") => (
            "tuple",
            "Stored reserves and timestamp",
            "getReserves() returns (uint112 reserve0, uint112 reserve1, uint32 blockTimestampLast)",
        ),
        (UniswapV2, "reserve0") => (
            "uint112",
            "Stored token0 reserve",
            "getReserves().reserve0 (uint112)",
        ),
        (UniswapV2, "reserve1") => (
            "uint112",
            "Stored token1 reserve",
            "getReserves().reserve1 (uint112)",
        ),
        (UniswapV2, "blockTimestampLast") => (
            "uint32",
            "Last reserve update mod 2^32",
            "getReserves().blockTimestampLast (uint32)",
        ),
        (UniswapV2, "price0CumulativeLast") => scalar!(
            "price0CumulativeLast()",
            "uint256",
            "Cumulative token1/token0 price"
        ),
        (UniswapV2, "price1CumulativeLast") => scalar!(
            "price1CumulativeLast()",
            "uint256",
            "Cumulative token0/token1 price"
        ),
        (UniswapV2, "kLast") => scalar!("kLast()", "uint256", "Reserve product saved for fees"),
        (UniswapV2, "MINIMUM_LIQUIDITY") => scalar!(
            "MINIMUM_LIQUIDITY()",
            "uint256",
            "LP units locked at first mint"
        ),
        (UniswapV2, "DOMAIN_SEPARATOR") => {
            scalar!("DOMAIN_SEPARATOR()", "bytes32", "EIP-712 domain separator")
        }
        (UniswapV2, "PERMIT_TYPEHASH") => {
            scalar!("PERMIT_TYPEHASH()", "bytes32", "EIP-712 permit type hash")
        }
        (UniswapV2, "nonces") => scalar!(
            "nonces(address owner)",
            "uint256",
            "Owner's current permit nonce"
        ),

        (UniswapV3, "fee") => scalar!("fee()", "uint24", "Swap fee in millionths"),
        (UniswapV3, "tickSpacing") => {
            scalar!("tickSpacing()", "int24", "Spacing between usable ticks")
        }
        (UniswapV3, "maxLiquidityPerTick") => scalar!(
            "maxLiquidityPerTick()",
            "uint128",
            "Liquidity limit per tick"
        ),
        (UniswapV3, "slot0") => (
            "tuple",
            "Price, tick, oracle and lock",
            concat!(
                "slot0() returns (uint160 sqrtPriceX96, int24 tick, uint16 observationIndex, ",
                "uint16 observationCardinality, uint16 observationCardinalityNext, ",
                "uint8 feeProtocol, bool unlocked)"
            ),
        ),
        (UniswapV3, "sqrtPriceX96") => (
            "uint160",
            "Q64.96 square root of price",
            "slot0().sqrtPriceX96 (uint160)",
        ),
        (UniswapV3, "tick") => ("int24", "Current signed tick", "slot0().tick (int24)"),
        (UniswapV3, "liquidity") => scalar!("liquidity()", "uint128", "Active in-range liquidity"),
        (UniswapV3, "feeGrowthGlobal0X128") => scalar!(
            "feeGrowthGlobal0X128()",
            "uint256",
            "Token0 fee growth (Q128.128)"
        ),
        (UniswapV3, "feeGrowthGlobal1X128") => scalar!(
            "feeGrowthGlobal1X128()",
            "uint256",
            "Token1 fee growth (Q128.128)"
        ),
        (UniswapV3, "protocolFees") => (
            "tuple",
            "Protocol fees owed per token",
            "protocolFees() returns (uint128 token0, uint128 token1)",
        ),
        (UniswapV3, "ticks") => (
            "tuple",
            "State at a signed tick index",
            concat!(
                "ticks(int24 tick) returns (uint128 liquidityGross, int128 liquidityNet, ",
                "uint256 feeGrowthOutside0X128, uint256 feeGrowthOutside1X128, ",
                "int56 tickCumulativeOutside, uint160 secondsPerLiquidityOutsideX128, ",
                "uint32 secondsOutside, bool initialized)"
            ),
        ),
        (UniswapV3, "tickBitmap") => scalar!(
            "tickBitmap(int16 wordPosition)",
            "uint256",
            "256 tick initialization flags"
        ),
        (UniswapV3, "positions") => (
            "tuple",
            "Pool position by 32-byte key",
            concat!(
                "positions(bytes32 key) returns (uint128 liquidity, uint256 feeGrowthInside0LastX128, ",
                "uint256 feeGrowthInside1LastX128, uint128 tokensOwed0, uint128 tokensOwed1)"
            ),
        ),
        (UniswapV3, "observations") => (
            "tuple",
            "Oracle observation by index",
            concat!(
                "observations(uint256 index) returns (uint32 blockTimestamp, int56 tickCumulative, ",
                "uint160 secondsPerLiquidityCumulativeX128, bool initialized)"
            ),
        ),
        _ => unreachable!("missing help for {} {getter}", template.name()),
    };
    GetterHelp {
        returns,
        description,
        signature,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_getter_has_compact_help() {
        for template in Template::ALL.into_iter().chain([Template::Auto]) {
            for &(name, _) in template.getters() {
                let h = help(template, name);
                let context = format!("{} {name}", template.name());
                assert!(!h.returns.trim().is_empty(), "{context}");
                assert!(!h.signature.trim().is_empty(), "{context}");
                assert!((1..=32).contains(&h.description.trim().len()), "{context}");
                match name {
                    "info" | "address" => assert!(!h.signature.contains(" returns "), "{context}"),
                    "reserve0" | "reserve1" | "blockTimestampLast" => {
                        assert!(h.signature.starts_with("getReserves()."), "{context}");
                    }
                    "tick" | "sqrtPriceX96" => {
                        assert!(h.signature.starts_with("slot0()."), "{context}")
                    }
                    _ => {
                        assert!(h.signature.starts_with(name), "{context}");
                        assert!(h.signature.contains(" returns ("), "{context}");
                    }
                }
            }
        }
    }
}
