//! Turn the short shell syntax into typed arguments before any RPC is sent.
use evm_glance::{Address, Info, ReadError, Reader, U256, format_amount};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Info,
    Address,
    Name,
    Symbol,
    Decimals,
    Supply,
    Balance(Address),
    MultiBalance(Address, U256),
    Allowance(Address, Address),
    Owner(U256),
    TokenUri(U256),
    Uri(U256),
}

pub enum Answer {
    Info(Info),
    Scalar { raw: String, units: Option<String> },
}

fn address(s: &str) -> Result<Address, String> {
    s.parse()
        .map_err(|_| format!("expected a 20-byte address, got {s:?}"))
}

fn token_id(s: &str) -> Result<U256, String> {
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            U256::from_str_radix(hex, 16)
        }
        None if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            U256::from_str_radix(s, 10)
        }
        _ => return Err(format!("expected a decimal or hex token ID, got {s:?}")),
    };
    n.map_err(|_| "token ID exceeds uint256".to_owned())
}

impl Query {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let Some((field, rest)) = args.split_first() else {
            return Ok(Self::Info);
        };
        if rest.is_empty()
            && let Ok(owner) = field.parse()
        {
            return Ok(Self::Balance(owner));
        }
        match (field.to_ascii_lowercase().as_str(), rest) {
            ("info", []) => Ok(Self::Info),
            ("address" | "addr", []) => Ok(Self::Address),
            ("name", []) => Ok(Self::Name),
            ("symbol", []) => Ok(Self::Symbol),
            ("decimals", []) => Ok(Self::Decimals),
            ("supply" | "totalsupply", []) => Ok(Self::Supply),
            ("balance" | "balanceof" | "bal", [owner]) => Ok(Self::Balance(address(owner)?)),
            ("balance" | "balanceof" | "bal", [owner, id]) => {
                Ok(Self::MultiBalance(address(owner)?, token_id(id)?))
            }
            ("allowance", [owner, spender]) => {
                Ok(Self::Allowance(address(owner)?, address(spender)?))
            }
            ("ownerof" | "owner", [id]) => Ok(Self::Owner(token_id(id)?)),
            ("tokenuri", [id]) => Ok(Self::TokenUri(token_id(id)?)),
            ("uri", [id]) => Ok(Self::Uri(token_id(id)?)),
            ("balance" | "balanceof" | "bal", _) => Err("expected balance OWNER [ID]".into()),
            ("allowance", _) => Err("expected allowance OWNER SPENDER".into()),
            ("ownerof" | "owner" | "tokenuri" | "uri", _) => Err(format!("expected {field} ID")),
            _ => Err(format!(
                "unknown field or wrong arguments for {field:?}, see evg --help"
            )),
        }
    }

    pub fn field(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Address => "address",
            Self::Name => "name",
            Self::Symbol => "symbol",
            Self::Decimals => "decimals",
            Self::Supply => "totalSupply",
            Self::Balance(_) | Self::MultiBalance(..) => "balanceOf",
            Self::Allowance(..) => "allowance",
            Self::Owner(_) => "ownerOf",
            Self::TokenUri(_) => "tokenURI",
            Self::Uri(_) => "uri",
        }
    }

    pub fn is_amount(self) -> bool {
        matches!(self, Self::Balance(_) | Self::Allowance(..) | Self::Supply)
    }

    /// The whole read runs on a single node. Never pair a balance from one
    /// competitor with decimals from another. Raw reads skip metadata entirely.
    pub async fn read(
        self,
        rpc: &Reader,
        token: Address,
        block: u64,
        scale: bool,
    ) -> Result<Answer, ReadError> {
        let raw = match self {
            Self::Info => return rpc.info(token, block).await.map(Answer::Info),
            Self::Address => token.to_string(),
            Self::Name => rpc
                .name(token, block)
                .await?
                .ok_or(ReadError::Decode("name()"))?,
            Self::Symbol => rpc
                .symbol(token, block)
                .await?
                .ok_or(ReadError::Decode("symbol()"))?,
            Self::Decimals => rpc
                .decimals(token, block)
                .await?
                .ok_or(ReadError::Decode("decimals()"))?
                .to_string(),
            Self::MultiBalance(owner, id) => rpc
                .balance_of_1155(token, owner, id, block)
                .await?
                .to_string(),
            Self::Owner(id) => rpc.owner_of(token, id, block).await?.to_string(),
            Self::TokenUri(id) => rpc.token_uri(token, id, block).await?,
            Self::Uri(id) => rpc.uri(token, id, block).await?,
            Self::Balance(_) | Self::Allowance(..) | Self::Supply => {
                let amount = async {
                    match self {
                        Self::Balance(owner) => rpc.balance_of(token, owner, block).await,
                        Self::Allowance(owner, spender) => {
                            rpc.allowance(token, owner, spender, block).await
                        }
                        Self::Supply => rpc.total_supply(token, block).await,
                        _ => unreachable!(),
                    }
                };
                let (value, decimals) = tokio::try_join!(amount, async {
                    if scale {
                        rpc.decimals(token, block).await
                    } else {
                        Ok(None)
                    }
                })?;
                return Ok(Answer::Scalar {
                    raw: value.to_string(),
                    units: decimals.map(|n| format_amount(value, n)),
                });
            }
        };
        Ok(Answer::Scalar { raw, units: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_shorthand_and_id_boundaries() {
        let owner = Address::ZERO.to_string();
        assert_eq!(
            Query::parse(&[owner]).unwrap(),
            Query::Balance(Address::ZERO)
        );
        assert_eq!(token_id("0xff").unwrap(), U256::from(255));
        assert_eq!(token_id(&U256::MAX.to_string()).unwrap(), U256::MAX);
        for bad in ["-1", "+1", "0x", "3.14", "", &format!("{}0", U256::MAX)] {
            assert!(token_id(bad).is_err());
        }
    }
}
