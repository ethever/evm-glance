//! Named read recipes shared by parsing, discovery and shell completion.
use evm_glance::Protocol;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Template {
    #[default]
    Auto,
    Erc20,
    Erc721,
    Erc1155,
    UniswapV2,
    UniswapV3,
}

impl Template {
    pub const ALL: [Self; 5] = [
        Self::Erc20,
        Self::Erc721,
        Self::Erc1155,
        Self::UniswapV2,
        Self::UniswapV3,
    ];

    pub fn parse(input: &str) -> Option<Self> {
        match input.to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "erc20" => Some(Self::Erc20),
            "erc721" => Some(Self::Erc721),
            "erc1155" => Some(Self::Erc1155),
            "uniswap-v2" | "v2" => Some(Self::UniswapV2),
            "uniswap-v3" | "v3" => Some(Self::UniswapV3),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Erc20 => "erc20",
            Self::Erc721 => "erc721",
            Self::Erc1155 => "erc1155",
            Self::UniswapV2 => "uniswap-v2",
            Self::UniswapV3 => "uniswap-v3",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Auto => "Detect ERC-20, ERC-721 or ERC-1155",
            Self::Erc20 => "ERC-20 token metadata, balances and allowances",
            Self::Erc721 => "ERC-721 collection, ownership and token URI",
            Self::Erc1155 => "ERC-1155 balances and URI templates",
            Self::UniswapV2 => "V2 pair reserves and LP token state",
            Self::UniswapV3 => "V3 pool slot0, liquidity, fees and tick state",
        }
    }

    pub fn protocol(self) -> Protocol {
        match self {
            Self::Erc20 => Protocol::Erc20,
            Self::Erc721 => Protocol::Erc721,
            Self::Erc1155 => Protocol::Erc1155,
            _ => Protocol::Unknown,
        }
    }

    pub fn is_pool(self) -> bool {
        matches!(self, Self::UniswapV2 | Self::UniswapV3)
    }

    /// Placeholder for the contract being read, separate from the method's inputs.
    pub fn target(self) -> &'static str {
        match self {
            Self::UniswapV2 => "PAIR_ADDRESS",
            Self::UniswapV3 => "POOL_ADDRESS",
            Self::Erc721 | Self::Erc1155 => "ADDRESS",
            Self::Auto | Self::Erc20 => "TOKEN",
        }
    }

    /// Accept the same spelling variants as on-chain reads, but show one
    /// canonical spelling in help, completions and scripts.
    pub fn getter(self, input: &str) -> Option<(&'static str, &'static str)> {
        let name = match input.to_ascii_lowercase().as_str() {
            "addr" => "address",
            "supply" => "totalSupply",
            "balance" | "bal" => "balanceOf",
            "owner" => "ownerOf",
            _ => input,
        };
        self.getters()
            .iter()
            .copied()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
    }

    /// Canonical getter names and their positional arguments. An empty
    /// argument string means no arguments; aliases stay out of the quick list.
    pub fn getters(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Auto => &[
                ("info", ""),
                ("address", ""),
                ("name", ""),
                ("symbol", ""),
                ("decimals", ""),
                ("totalSupply", ""),
                ("balanceOf", "OWNER [ID]"),
                ("allowance", "OWNER SPENDER"),
                ("ownerOf", "ID"),
                ("tokenURI", "ID"),
                ("uri", "ID"),
            ],
            Self::Erc20 => &[
                ("info", ""),
                ("address", ""),
                ("name", ""),
                ("symbol", ""),
                ("decimals", ""),
                ("totalSupply", ""),
                ("balanceOf", "OWNER"),
                ("allowance", "OWNER SPENDER"),
            ],
            Self::Erc721 => &[
                ("info", ""),
                ("address", ""),
                ("name", ""),
                ("symbol", ""),
                ("totalSupply", ""),
                ("balanceOf", "OWNER"),
                ("ownerOf", "ID"),
                ("tokenURI", "ID"),
            ],
            Self::Erc1155 => &[
                ("info", ""),
                ("address", ""),
                ("name", ""),
                ("symbol", ""),
                ("balanceOf", "OWNER ID"),
                ("uri", "ID"),
            ],
            Self::UniswapV2 => &[
                ("info", ""),
                ("address", ""),
                ("factory", ""),
                ("token0", ""),
                ("token1", ""),
                ("getReserves", ""),
                ("reserve0", ""),
                ("reserve1", ""),
                ("blockTimestampLast", ""),
                ("price0CumulativeLast", ""),
                ("price1CumulativeLast", ""),
                ("kLast", ""),
                ("name", ""),
                ("symbol", ""),
                ("decimals", ""),
                ("totalSupply", ""),
                ("balanceOf", "OWNER"),
                ("allowance", "OWNER SPENDER"),
                ("MINIMUM_LIQUIDITY", ""),
                ("DOMAIN_SEPARATOR", ""),
                ("PERMIT_TYPEHASH", ""),
                ("nonces", "OWNER"),
            ],
            Self::UniswapV3 => &[
                ("info", ""),
                ("address", ""),
                ("factory", ""),
                ("token0", ""),
                ("token1", ""),
                ("fee", ""),
                ("tickSpacing", ""),
                ("maxLiquidityPerTick", ""),
                ("slot0", ""),
                ("sqrtPriceX96", ""),
                ("tick", ""),
                ("liquidity", ""),
                ("feeGrowthGlobal0X128", ""),
                ("feeGrowthGlobal1X128", ""),
                ("protocolFees", ""),
                ("ticks", "TICK"),
                ("tickBitmap", "WORD"),
                ("positions", "KEY"),
                ("observations", "INDEX"),
            ],
        }
    }
}
