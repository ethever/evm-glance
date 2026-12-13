//! Offline lookups for supported networks and token contracts.
//!
//! Symbols are local shortcuts. The identity of a contract is always the pair
//! (chain ID, address). See `docs/tokens.md` for sources and bridged variants.

use alloy::primitives::{Address, address};

/// A known network and its public, rate-limited HTTPS endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chain {
    pub id: u64,
    pub name: &'static str,
    pub rpc_url: &'static str,
}

/// A chain-specific token shortcut. The on-chain `symbol()` may differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub chain_id: u64,
    pub symbol: &'static str,
    pub address: Address,
}

/// Mainnets served by Allnodes' PublicNode. Other chain IDs require a custom RPC.
pub static CHAINS: &[Chain] = &[
    Chain {
        id: 1,
        name: "ethereum",
        rpc_url: "https://ethereum-rpc.publicnode.com",
    },
    Chain {
        id: 56,
        name: "bsc",
        rpc_url: "https://bsc-rpc.publicnode.com",
    },
    Chain {
        id: 8453,
        name: "base",
        rpc_url: "https://base-rpc.publicnode.com",
    },
    Chain {
        id: 42161,
        name: "arbitrum",
        rpc_url: "https://arbitrum-one-rpc.publicnode.com",
    },
    Chain {
        id: 10,
        name: "optimism",
        rpc_url: "https://optimism-rpc.publicnode.com",
    },
    Chain {
        id: 137,
        name: "polygon",
        rpc_url: "https://polygon-bor-rpc.publicnode.com",
    },
];

const fn asset(chain_id: u64, symbol: &'static str, address: Address) -> Token {
    Token {
        chain_id,
        symbol,
        address,
    }
}

/// Curated contract addresses, parsed at compile time by Alloy.
#[rustfmt::skip]
pub static TOKENS: &[Token] = &[
    // Ethereum
    asset(1, "WETH", address!("C02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2")),
    asset(1, "USDC", address!("A0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48")),
    asset(1, "USDT", address!("dAC17F958D2ee523a2206206994597C13D831ec7")),
    asset(1, "DAI", address!("6B175474E89094C44Da98b954EedeAC495271d0F")),
    asset(1, "WBTC", address!("2260FAC5E5542a773Aa44fBCfeDf7C193bc2C599")),
    // BNB Smart Chain. The three stablecoins are Binance-Peg contracts.
    asset(56, "WBNB", address!("bb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c")),
    asset(56, "USDC", address!("8AC76a51cc950d9822D68b83fE1Ad97B32Cd580d")),
    asset(56, "USDT", address!("55d398326f99059fF775485246999027B3197955")),
    asset(56, "DAI", address!("1af3f329e8be154074d8769d1ffa4ee058b1dbc3")),
    // Base. USDbC is the bridged contract and USDC is Circle's deployment.
    asset(8453, "WETH", address!("4200000000000000000000000000000000000006")),
    asset(8453, "USDC", address!("833589fCD6eDb6E08f4c7C32D4f71b54bdA02913")),
    asset(8453, "USDbC", address!("d9aAEc86B65D86f6A7B5B1b0c42FFA531710b6CA")),
    asset(8453, "DAI", address!("50c5725949A6F0c72E6C4a641F24049A917DB0Cb")),
    // Arbitrum One
    asset(42161, "WETH", address!("82aF49447D8a07e3bd95BD0d56f35241523fBab1")),
    asset(42161, "USDC", address!("af88d065e77c8cC2239327C5EDb3A432268e5831")),
    asset(42161, "USDC.e", address!("FF970A61A04b1cA14834A43f5dE4533eBDDB5CC8")),
    asset(42161, "USDT0", address!("Fd086bC7CD5C481DCC9C85ebE478A1C0b69FCbb9")),
    asset(42161, "DAI", address!("DA10009cBd5D07dd0CeCc66161FC93D7c9000da1")),
    asset(42161, "WBTC", address!("2f2a2543B76A4166549F7aaB2e75Bef0aefC5B0f")),
    // OP Mainnet
    asset(10, "WETH", address!("4200000000000000000000000000000000000006")),
    asset(10, "USDC", address!("0b2C639c533813f4Aa9D7837CAf62653d097Ff85")),
    asset(10, "USDC.e", address!("7F5c764cBc14f9669B88837ca1490cCa17c31607")),
    asset(10, "USDT", address!("94b008aA00579c1307B0EF2c499aD98a8ce58e58")),
    asset(10, "USDT0", address!("01bFF41798a0BcF287b996046Ca68b395DbC1071")),
    asset(10, "DAI", address!("DA10009cBd5D07dd0CeCc66161FC93D7c9000da1")),
    asset(10, "WBTC", address!("68f180fcce6836688e9084f035309e29bf0a2095")),
    // Polygon PoS
    asset(137, "WPOL", address!("0d500B1d8E8eF31E21C99d1Db9A6444d3ADf1270")),
    asset(137, "WETH", address!("7ceB23fD6bC0adD59E62ac25578270cFf1b9f619")),
    asset(137, "USDC", address!("3c499c542cEF5E3811e1192ce70d8cC03d5c3359")),
    asset(137, "USDC.e", address!("2791Bca1f2de4661ED88A30C99A7a9449Aa84174")),
    asset(137, "USDT0", address!("c2132D05D31c914a87C6611C10748AEb04B58e8F")),
    asset(137, "DAI", address!("8f3Cf7ad23Cd3CaDbD9735AFf958023239c6A063")),
    asset(137, "WBTC", address!("1BFD67037B42Cf73acF2047067bd4F2C47D9BfD6")),
];

/// Look up metadata only for networks with a built-in endpoint.
pub fn chain(id: u64) -> Option<&'static Chain> {
    CHAINS.iter().find(|entry| entry.id == id)
}

/// Parse a known name or an unsigned decimal or `0x` chain ID.
/// Numeric IDs do not need an entry in [CHAINS].
pub fn parse_chain(input: &str) -> Option<u64> {
    let input = input.trim();
    if let Some(hex) = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
    {
        if hex.starts_with('+') {
            return None;
        }
        return u64::from_str_radix(hex, 16).ok();
    }
    if input.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return input.parse().ok();
    }
    let id = match input.to_ascii_lowercase().as_str() {
        "eth" | "mainnet" | "ethereum-mainnet" => 1,
        "bnb" | "bnb-smart-chain" | "binance-smart-chain" => 56,
        "base-mainnet" => 8453,
        "arb" | "arb1" | "arbitrum-one" => 42161,
        "op" | "op-mainnet" => 10,
        "matic" | "polygon-pos" => 137,
        name => CHAINS.iter().find(|entry| entry.name == name)?.id,
    };
    Some(id)
}

/// Resolve a shortcut strictly within one chain. Unknown pairs return `None`.
pub fn token(chain_id: u64, symbol: &str) -> Option<&'static Token> {
    let symbol = symbol.trim();
    let symbol = match chain_id {
        56 if symbol.eq_ignore_ascii_case("BSC-USD") => "USDT",
        137 if symbol.eq_ignore_ascii_case("WMATIC") => "WPOL",
        137 | 42161 if symbol.eq_ignore_ascii_case("USDT") => "USDT0",
        _ => symbol,
    };
    TOKENS
        .iter()
        .find(|t| t.chain_id == chain_id && t.symbol.eq_ignore_ascii_case(symbol))
}

/// Use only when no chain was specified. Never infer a default from table order.
/// Multi-chain shortcuts without an Ethereum deployment need an explicit chain.
pub fn default_chain(symbol: &str) -> Option<u64> {
    let symbol = symbol.trim();
    match symbol.to_ascii_uppercase().as_str() {
        "WBNB" | "BSC-USD" => Some(56),
        "USDBC" => Some(8453),
        "WPOL" | "WMATIC" => Some(137),
        _ => token(1, symbol).map(|t| t.chain_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn registry_entries_are_unique_and_resolvable() {
        let mut ids = HashSet::new();
        for c in CHAINS {
            assert!(ids.insert(c.id));
            assert!(c.rpc_url.starts_with("https://"));
            assert_eq!(chain(c.id), Some(c));
            assert_eq!(parse_chain(c.name), Some(c.id));
        }
        let mut names = HashSet::new();
        let mut contracts = HashSet::new();
        for t in TOKENS {
            assert!(ids.contains(&t.chain_id));
            assert!(names.insert((t.chain_id, t.symbol.to_ascii_uppercase())));
            assert!(contracts.insert((t.chain_id, t.address)));
            assert_ne!(t.address, Address::ZERO);
            assert_eq!(token(t.chain_id, t.symbol), Some(t));
        }
    }

    #[test]
    fn defaults_use_the_publicnode_mainnet_rpc_for_each_chain() {
        let expected = [
            (1, "ethereum"),
            (56, "bsc"),
            (8453, "base"),
            (42161, "arbitrum-one"),
            (10, "optimism"),
            (137, "polygon-bor"),
        ];
        assert_eq!(CHAINS.len(), expected.len());
        for (id, network) in expected {
            assert_eq!(
                chain(id).unwrap().rpc_url,
                format!("https://{network}-rpc.publicnode.com")
            );
        }
    }

    #[test]
    fn chain_input_accepts_names_and_custom_ids() {
        assert_eq!(parse_chain("  eTh "), Some(1));
        assert_eq!(parse_chain("BNB"), Some(56));
        assert_eq!(parse_chain("arB"), Some(42161));
        assert_eq!(parse_chain("0xA"), Some(10));
        assert_eq!(parse_chain("0X38"), Some(56));
        assert_eq!(parse_chain("31337"), Some(31337));
        assert_eq!(chain(31337), None);
        for bad in ["", "test", "-1", "+1", "0x", "0x+1", "18446744073709551616"] {
            assert_eq!(parse_chain(bad), None);
        }
    }

    #[test]
    fn defaults_do_not_leak_into_explicit_chain_lookups() {
        assert_eq!(default_chain("wEtH"), Some(1));
        assert_eq!(default_chain("usdt"), Some(1));
        assert_eq!(default_chain("wbnb"), Some(56));
        assert_eq!(default_chain("USDC.e"), None);
        assert_eq!(default_chain("USDT0"), None);
        assert_eq!(default_chain("unknown"), None);
        assert_eq!(token(56, "wEth"), None);
        assert_eq!(token(1, "wbnb"), None);
        assert_eq!(token(31337, "USDC"), None);
        assert_eq!(
            token(56, "wBnb").unwrap().address,
            address!("bb4cdb9cbd36b01bd1cbaebf2de08d9173bc095c")
        );
    }

    #[test]
    fn bridged_variants_have_distinct_addresses() {
        for (id, bridged) in [
            (8453, "usdbc"),
            (42161, "USDC.e"),
            (10, "usdc.e"),
            (137, "USDC.e"),
        ] {
            assert_ne!(
                token(id, "USDC").unwrap().address,
                token(id, bridged).unwrap().address
            );
        }
        assert_ne!(
            token(1, "USDT").unwrap().address,
            token(56, "USDT").unwrap().address
        );
        assert_eq!(token(56, "bsc-usd"), token(56, "USDT"));
        assert_eq!(token(137, "wmatic"), token(137, "WPOL"));
        assert_eq!(token(42161, "usdt"), token(42161, "USDT0"));
        assert_ne!(
            token(10, "USDT").unwrap().address,
            token(10, "USDT0").unwrap().address
        );
    }
}
