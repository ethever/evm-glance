//! Turn the short shell syntax into typed arguments before any RPC is sent.
use crate::{pool_query::PoolQuery, template::Template, view::Field};
use evm_glance::{Address, Info, Overview, ReadError, Reader, U256};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
    Pool(PoolQuery),
}

#[derive(Serialize, Deserialize)]
pub enum Answer {
    Info(Box<Summary>),
    Scalar { raw: String, decimals: Option<u8> },
    View(Vec<Field>),
}

#[derive(Serialize, Deserialize)]
pub enum Metadata {
    Basic(Info),
    Extended(Box<Overview>),
}

#[derive(Serialize, Deserialize)]
pub struct Account {
    pub address: Address,
    pub balance: U256,
    pub approval: Option<(Address, U256)>,
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    pub data: Metadata,
    pub account: Option<Account>,
}

/// Reading extra metadata or decimals changes the RPCs needed for the same
/// field. Presentation details such as colors do not belong in the cache key.
#[derive(Clone, Copy, Serialize)]
pub struct ReadOptions {
    pub template: Template,
    pub extended: bool,
    pub scale: bool,
    pub account: Option<Address>,
    pub spender: Option<Address>,
}

impl Answer {
    pub fn complete(&self) -> bool {
        match self {
            Self::Info(summary) => !matches!(&summary.data, Metadata::Extended(o) if o.incomplete),
            Self::Scalar { .. } | Self::View(_) => true,
        }
    }
}

impl Summary {
    /// The account, allowance and metadata share the same endpoint and block.
    /// A requested balance or allowance must succeed, even if metadata is optional.
    async fn read(
        rpc: &Reader,
        token: Address,
        block: u64,
        options: ReadOptions,
    ) -> Result<Self, ReadError> {
        let metadata = async {
            if options.extended {
                rpc.overview_as(token, block, options.template.protocol())
                    .await
                    .map(|v| Metadata::Extended(Box::new(v)))
            } else {
                rpc.info_as(token, block, options.template.protocol())
                    .await
                    .map(Metadata::Basic)
            }
        };
        let account = async {
            let Some(address) = options.account else {
                return Ok(None);
            };
            let (balance, approval) =
                tokio::try_join!(rpc.balance_of(token, address, block), async {
                    if let Some(spender) = options.spender {
                        let value = rpc.allowance(token, address, spender, block).await?;
                        Ok(Some((spender, value)))
                    } else {
                        Ok(None)
                    }
                })?;
            Ok(Some(Account {
                address,
                balance,
                approval,
            }))
        };
        let (data, account) = tokio::try_join!(metadata, account)?;
        Ok(Self { data, account })
    }
}

/// Parse account arguments only. Contract identifiers still go through resolve().
pub(crate) fn address(s: &str) -> Result<Address, String> {
    if s.eq_ignore_ascii_case("zero") || s.eq_ignore_ascii_case("az") {
        return Ok(Address::ZERO);
    }
    let (digits, radix) = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex)
            if (1..=40).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            (hex, 16)
        }
        // Preserve unprefixed full addresses, including all-numeric ones.
        None if s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) => (s, 16),
        None if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => (s, 10),
        _ => {
            return Err(format!(
                "expected a full address, 0x-prefixed hex (1–40 digits) or a decimal integer, got {s:?}. Use 0 for the zero address"
            ));
        }
    };
    // from_word takes the low 20 bytes. Check the width before conversion so
    // a value outside the address space can never wrap to a different account.
    let value = U256::from_str_radix(digits, radix)
        .ok()
        .filter(|value| value.bit_len() <= 160)
        .ok_or_else(|| "address exceeds 160 bits".to_owned())?;
    Ok(Address::from_word(value.into()))
}

pub(crate) fn token_id(s: &str) -> Result<U256, String> {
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
    pub fn parse_for(template: Template, args: &[String]) -> Result<Self, String> {
        if template.is_pool()
            && let Some(query) = PoolQuery::parse(template, args)?
        {
            return Ok(Self::Pool(query));
        }
        let query = Self::parse(args)?;
        let valid = template == Template::Auto
            || (template
                .getters()
                .iter()
                .any(|(field, _)| *field == query.field())
                && match query {
                    Self::MultiBalance(..) => template == Template::Erc1155,
                    Self::Balance(_) => template != Template::Erc1155,
                    _ => true,
                });
        if !valid {
            return Err(format!(
                "invalid query for {}; use evg templates {}",
                template.name(),
                template.name()
            ));
        }
        Ok(query)
    }

    pub fn parse(args: &[String]) -> Result<Self, String> {
        let Some((field, rest)) = args.split_first() else {
            return Ok(Self::Info);
        };
        match (field.to_ascii_lowercase().as_str(), rest) {
            ("info", []) => Ok(Self::Info),
            ("address" | "addr", []) => Ok(Self::Address),
            ("name", []) => Ok(Self::Name),
            ("symbol", []) => Ok(Self::Symbol),
            ("decimals", []) => Ok(Self::Decimals),
            ("totalsupply" | "supply", []) => Ok(Self::Supply),
            ("balanceof" | "balance" | "bal", [owner]) => Ok(Self::Balance(address(owner)?)),
            ("balanceof" | "balance" | "bal", [owner, id]) => {
                Ok(Self::MultiBalance(address(owner)?, token_id(id)?))
            }
            ("allowance", [owner, spender]) => {
                Ok(Self::Allowance(address(owner)?, address(spender)?))
            }
            ("ownerof" | "owner", [id]) => Ok(Self::Owner(token_id(id)?)),
            ("tokenuri", [id]) => Ok(Self::TokenUri(token_id(id)?)),
            ("uri", [id]) => Ok(Self::Uri(token_id(id)?)),
            ("balanceof" | "balance" | "bal", _) => {
                Err("expected balanceOf OWNER [ID]. Use 0 for the zero address".into())
            }
            ("allowance", _) => {
                Err("expected allowance OWNER SPENDER. Use 0 for the zero address".into())
            }
            ("ownerof" | "owner" | "tokenuri" | "uri", _) => Err(format!("expected {field} ID")),
            (_, []) => address(field)
                .map(Self::Balance)
                .map_err(|e| format!("unknown field or invalid owner. {e}")),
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
            Self::Pool(query) => query.field(),
        }
    }

    pub fn is_amount(self) -> bool {
        matches!(self, Self::Balance(_) | Self::Allowance(..) | Self::Supply)
            || matches!(self, Self::Pool(q) if q.is_amount())
    }

    pub fn uses_decimals(self) -> bool {
        self.is_amount() || matches!(self, Self::Pool(q) if q.uses_decimals())
    }

    pub fn is_info(self) -> bool {
        self == Self::Info || matches!(self, Self::Pool(q) if q.is_info())
    }

    pub fn is_group(self) -> bool {
        self.is_info() || matches!(self, Self::Pool(q) if q.is_group())
    }

    /// Quantities accept scientific or fixed-exponent display; token IDs,
    /// decimals metadata, addresses and even numeric-looking names do not.
    pub fn is_quantity(self) -> bool {
        self.is_amount() || matches!(self, Self::MultiBalance(..))
    }

    /// The whole read runs on a single node. Never pair a balance from one
    /// competitor with decimals from another. Raw reads skip metadata entirely.
    pub async fn read(
        self,
        rpc: &Reader,
        token: Address,
        block: u64,
        options: ReadOptions,
    ) -> Result<Answer, ReadError> {
        let raw = match self {
            Self::Pool(query) => return query.read(rpc, token, block, options).await,
            Self::Info => {
                return Ok(Answer::Info(Box::new(
                    Summary::read(rpc, token, block, options).await?,
                )));
            }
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
                    if options.scale {
                        rpc.decimals(token, block).await
                    } else {
                        Ok(None)
                    }
                })?;
                return Ok(Answer::Scalar {
                    raw: value.to_string(),
                    decimals,
                });
            }
        };
        Ok(Answer::Scalar {
            raw,
            // Only store precision actually returned by decimals(). The
            // renderer handles whole-item ERC-1155 token units separately.
            decimals: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_integers_are_left_padded_without_changing_full_addresses() {
        for zero in ["0", "0x0", "zero", "az"] {
            assert_eq!(address(zero).unwrap(), Address::ZERO);
            assert_eq!(
                Query::parse(&[zero.into()]).unwrap(),
                Query::Balance(Address::ZERO)
            );
        }
        for (input, value) in [("1", 1), ("0x1", 1), ("10", 10), ("0X10", 16)] {
            assert_eq!(address(input).unwrap(), Address::with_last_byte(value));
        }
        let full = format!("{:040}", 10);
        assert_eq!(address(&full).unwrap(), Address::with_last_byte(16));
        assert_eq!(
            address(&"aB".repeat(20)).unwrap(),
            Address::repeat_byte(0xab)
        );
        let limit = U256::ONE << 160usize;
        assert_eq!(
            address(&(limit - U256::ONE).to_string()).unwrap(),
            Address::repeat_byte(0xff)
        );
        assert!(address(&limit.to_string()).is_err());
    }

    #[test]
    fn invalid_account_inputs_cannot_silently_become_zero() {
        for bad in [
            "", " ", "-1", "+1", "0x", "0X", "0xz", "dead", "1_0", "0.1", " 1", "1 ",
        ] {
            assert!(address(bad).is_err(), "{bad:?}");
            assert!(Query::parse(&[bad.into()]).is_err(), "{bad:?}");
        }
        assert!(address(&format!("0x{}", "0".repeat(41))).is_err());
        for args in [
            vec!["balanceOf".into()],
            vec!["balanceOf".into(), "".into()],
        ] {
            assert!(Query::parse(&args).unwrap_err().contains("Use 0"));
        }
    }

    #[test]
    fn query_aliases_and_overview_flags_share_account_syntax() {
        use clap::Parser;

        let one = Address::with_last_byte(1);
        for field in ["balanceOf", "balance", "bal"] {
            let query = Query::parse(&[field.into(), "0x1".into()]).unwrap();
            assert_eq!(query, Query::Balance(one));
            assert_eq!(query.field(), "balanceOf");
        }
        for field in ["totalSupply", "supply"] {
            assert_eq!(
                Query::parse(&[field.into()]).unwrap().field(),
                "totalSupply"
            );
        }
        assert_eq!(
            Query::parse(&["balanceOf".into(), "az".into(), "0xff".into()]).unwrap(),
            Query::MultiBalance(Address::ZERO, U256::from(255))
        );
        assert_eq!(
            Query::parse(&["allowance".into(), "zero".into(), "1".into()]).unwrap(),
            Query::Allowance(Address::ZERO, one)
        );
        let cli = crate::Cli::try_parse_from(["evg", "weth", "--account", "0", "--spender", "0X1"])
            .unwrap();
        assert_eq!(cli.account, Some(Address::ZERO));
        assert_eq!(cli.spender, Some(one));
        assert!(crate::Cli::try_parse_from(["evg", "weth", "--account", "dead"]).is_err());
    }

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
