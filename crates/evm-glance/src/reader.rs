//! Typed, read-only contract calls at an explicit block height.

use std::{fmt, future::IntoFuture, time::Duration};

use abi::{MultiToken, Token};
use alloy::{
    primitives::{Address, Bytes, U256},
    providers::{Provider, RootProvider},
    rpc::types::TransactionRequest,
    sol_types::SolCall,
    transports::{TransportError, http::reqwest::Url},
};
use thiserror::Error;

// Use the same ABI for the ERC-20 and ERC-721 methods that share a selector.
// The two-argument ERC-1155 balanceOf lives in its own namespace.
mod abi {
    alloy::sol! {
        interface Token {
            function name() external view returns (string);
            function symbol() external view returns (string);
            function decimals() external view returns (uint8);
            function totalSupply() external view returns (uint256);
            function balanceOf(address owner) external view returns (uint256);
            function allowance(address owner, address spender) external view returns (uint256);
            function supportsInterface(bytes4 interfaceId) external view returns (bool);
            function ownerOf(uint256 id) external view returns (address);
            function tokenURI(uint256 id) external view returns (string);
        }

        interface MultiToken {
            function balanceOf(address owner, uint256 id) external view returns (uint256);
            function uri(uint256 id) external view returns (string);
        }
    }
}

/// Best-effort classification from the contract's responses at one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Erc20,
    Erc721,
    Erc1155,
    /// Insufficient or conflicting evidence.
    Unknown,
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Erc20 => "erc20",
            Self::Erc721 => "erc721",
            Self::Erc1155 => "erc1155",
            Self::Unknown => "unknown",
        })
    }
}

/// Metadata observed on chain. A reverted or undecodable field is absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub protocol: Protocol,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    /// Raw units as returned by totalSupply(), including a legitimate zero.
    pub total_supply: Option<U256>,
}

/// Errors omit the endpoint URL and raw server messages, which can contain credentials.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadError {
    #[error("expected an HTTP or HTTPS RPC URL")]
    InvalidUrl,
    #[error("no contract code at {token} in block {block}")]
    NoCode { token: Address, block: u64 },
    #[error("{0} timed out")]
    Timeout(&'static str),
    #[error("RPC transport or response error during {0}")]
    Transport(&'static str),
    #[error("RPC error {code} during {method}")]
    Rpc { method: &'static str, code: i64 },
    #[error("{0} reverted")]
    Reverted(&'static str),
    #[error("empty or invalid ABI response to {0}")]
    Decode(&'static str),
}

/// A cloneable HTTP reader. Clones share the provider's connection pool.
#[derive(Clone)]
pub struct Reader {
    provider: RootProvider,
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}

impl Reader {
    /// Parse an endpoint locally. The first query establishes the connection.
    /// Each individual RPC request has a 15-second timeout.
    pub fn new(url: &str) -> Result<Self, ReadError> {
        let url = Url::parse(url).map_err(|_| ReadError::InvalidUrl)?;
        if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
            return Err(ReadError::InvalidUrl);
        }
        Ok(Self {
            provider: RootProvider::new_http(url),
        })
    }

    /// Query the chain ID reported by this RPC endpoint.
    pub async fn chain_id(&self) -> Result<u64, ReadError> {
        request("eth_chainId", self.provider.get_chain_id()).await
    }

    /// Resolve the latest height once before a group of related reads.
    pub async fn block_number(&self) -> Result<u64, ReadError> {
        request("eth_blockNumber", self.provider.get_block_number()).await
    }

    /// Fetch runtime bytecode. An address with no code returns empty bytes.
    pub async fn code_at(&self, token: Address, block: u64) -> Result<Bytes, ReadError> {
        request(
            "eth_getCode",
            self.provider.get_code_at(token).number(block),
        )
        .await
    }

    async fn raw<C: SolCall>(
        &self,
        token: Address,
        call: C,
        block: u64,
    ) -> Result<Bytes, ReadError> {
        let tx = TransactionRequest::default()
            .to(token)
            .input(Bytes::from(call.abi_encode()).into());
        request(C::SIGNATURE, self.provider.call(tx).number(block)).await
    }

    /// Run a typed Solidity call via eth_call, including calls defined by the caller
    /// with Alloy's sol! macro. No transaction is signed or submitted.
    pub async fn call<C: SolCall>(
        &self,
        token: Address,
        call: C,
        block: u64,
    ) -> Result<C::Return, ReadError> {
        decode::<C>(&self.raw(token, call, block).await?)
    }

    /// Fetch optional metadata and infer the token standard at the same height.
    ///
    /// ERC-165 declarations take precedence over ERC-20 heuristics. Contracts can
    /// return arbitrary data, so a classification cannot certify compliance.
    pub async fn info(&self, token: Address, block: u64) -> Result<Info, ReadError> {
        if self.code_at(token, block).await?.is_empty() {
            return Err(ReadError::NoCode { token, block });
        }

        let (name, symbol, decimals, total_supply, declared) = tokio::try_join!(
            self.name(token, block),
            self.symbol(token, block),
            self.decimals(token, block),
            optional(self.total_supply(token, block)),
            self.declared_protocol(token, block),
        )?;

        // ERC-20 makes decimals optional. For older implementations, probe two
        // required getters using the contract's address without assuming a holder.
        let protocol = match declared {
            Some(protocol) => protocol,
            None if total_supply.is_none() => Protocol::Unknown,
            None if decimals.is_some() => Protocol::Erc20,
            None => {
                let (balance, allowance) = tokio::try_join!(
                    optional(self.balance_of(token, token, block)),
                    optional(self.allowance(token, token, token, block)),
                )?;
                if balance.is_some() && allowance.is_some() {
                    Protocol::Erc20
                } else {
                    Protocol::Unknown
                }
            }
        };
        Ok(Info {
            protocol,
            name,
            symbol,
            decimals,
            total_supply,
        })
    }

    async fn declared_protocol(
        &self,
        token: Address,
        block: u64,
    ) -> Result<Option<Protocol>, ReadError> {
        let supports = |id: [u8; 4]| {
            optional(self.call(
                token,
                Token::supportsInterfaceCall {
                    interfaceId: id.into(),
                },
                block,
            ))
        };
        // The positive and negative ERC-165 controls reject catch-all fallbacks.
        // These read-only probes do not certify the standard's STATICCALL gas bound.
        if supports(Token::supportsInterfaceCall::SELECTOR).await? != Some(true)
            || supports([0xff; 4]).await? != Some(false)
        {
            return Ok(None);
        }
        let (nft, multi) = tokio::try_join!(
            supports([0x80, 0xac, 0x58, 0xcd]),
            supports([0xd9, 0xb6, 0x7a, 0x26]),
        )?;
        Ok(match (nft, multi) {
            (Some(true), Some(true)) => Some(Protocol::Unknown),
            (Some(true), _) => Some(Protocol::Erc721),
            (_, Some(true)) => Some(Protocol::Erc1155),
            _ => None,
        })
    }

    /// Optional token or collection name, including legacy bytes32 returns.
    pub async fn name(&self, token: Address, block: u64) -> Result<Option<String>, ReadError> {
        let data = optional(self.raw(token, Token::nameCall {}, block)).await?;
        Ok(data.and_then(|data| metadata::<Token::nameCall>(&data)))
    }

    /// Optional ticker symbol, including legacy bytes32 returns.
    pub async fn symbol(&self, token: Address, block: u64) -> Result<Option<String>, ReadError> {
        let data = optional(self.raw(token, Token::symbolCall {}, block)).await?;
        Ok(data.and_then(|data| metadata::<Token::symbolCall>(&data)))
    }

    /// Optional decimal precision. An absent value is never replaced by 18.
    pub async fn decimals(&self, token: Address, block: u64) -> Result<Option<u8>, ReadError> {
        optional(self.call(token, Token::decimalsCall {}, block)).await
    }

    /// Read totalSupply() in raw units, requiring a valid response.
    pub async fn total_supply(&self, token: Address, block: u64) -> Result<U256, ReadError> {
        self.call(token, Token::totalSupplyCall {}, block).await
    }

    /// ERC-20 raw balance or ERC-721 token count.
    pub async fn balance_of(
        &self,
        token: Address,
        owner: Address,
        block: u64,
    ) -> Result<U256, ReadError> {
        self.call(token, Token::balanceOfCall { owner }, block)
            .await
    }

    /// ERC-20 allowance in raw units.
    pub async fn allowance(
        &self,
        token: Address,
        owner: Address,
        spender: Address,
        block: u64,
    ) -> Result<U256, ReadError> {
        self.call(token, Token::allowanceCall { owner, spender }, block)
            .await
    }

    /// ERC-721 owner of a particular token ID.
    pub async fn owner_of(
        &self,
        token: Address,
        id: U256,
        block: u64,
    ) -> Result<Address, ReadError> {
        self.call(token, Token::ownerOfCall { id }, block).await
    }

    /// Return the ERC-721 token URI without fetching its contents.
    pub async fn token_uri(
        &self,
        token: Address,
        id: U256,
        block: u64,
    ) -> Result<String, ReadError> {
        self.call(token, Token::tokenURICall { id }, block).await
    }

    /// ERC-1155 balance of one token ID.
    pub async fn balance_of_1155(
        &self,
        token: Address,
        owner: Address,
        id: U256,
        block: u64,
    ) -> Result<U256, ReadError> {
        self.call(token, MultiToken::balanceOfCall { owner, id }, block)
            .await
    }

    /// Return the ERC-1155 URI verbatim, preserving any `{id}` placeholder.
    pub async fn uri(&self, token: Address, id: U256, block: u64) -> Result<String, ReadError> {
        self.call(token, MultiToken::uriCall { id }, block).await
    }
}

async fn request<T>(
    method: &'static str,
    call: impl IntoFuture<Output = Result<T, TransportError>>,
) -> Result<T, ReadError> {
    tokio::time::timeout(Duration::from_secs(15), call)
        .await
        .map_err(|_| ReadError::Timeout(method))?
        .map_err(|err| match err {
            TransportError::ErrorResp(e) => {
                // Common RPC clients use code 3 or a generic code with a revert message.
                let message = e.message.to_ascii_lowercase();
                if e.code == 3
                    || message.contains("execution reverted")
                    || message.starts_with("revert")
                    || message.contains("exception while processing transaction: revert")
                {
                    ReadError::Reverted(method)
                } else {
                    ReadError::Rpc {
                        method,
                        code: e.code,
                    }
                }
            }
            _ => ReadError::Transport(method),
        })
}

// Optional queries may fail at the contract level. A transport error, a rate
// limit, or missing historical state must still fail the enclosing operation.
async fn optional<T>(
    call: impl Future<Output = Result<T, ReadError>>,
) -> Result<Option<T>, ReadError> {
    match call.await {
        Ok(value) => Ok(Some(value)),
        Err(ReadError::Reverted(_) | ReadError::Decode(_)) => Ok(None),
        Err(err) => Err(err),
    }
}

fn decode<C: SolCall>(data: &[u8]) -> Result<C::Return, ReadError> {
    let invalid = || ReadError::Decode(C::SIGNATURE);
    let value = C::abi_decode_returns_validate(data).map_err(|_| invalid())?;
    // Reject noncanonical encodings, including an unrelated multi-word return
    // whose leading word could otherwise look like a scalar balance or boolean.
    if C::abi_encode_returns(&value) != data {
        return Err(invalid());
    }
    Ok(value)
}

fn metadata<C: SolCall<Return = String>>(data: &[u8]) -> Option<String> {
    if data.len() != 32 {
        return decode::<C>(data).ok();
    }
    // A dynamic ABI string needs at least two words. Older tokens instead
    // right-pad one word with zeroes. Reject embedded NULs and invalid UTF-8.
    let text = std::str::from_utf8(data).ok()?.trim_end_matches('\0');
    (!text.is_empty() && !text.contains('\0')).then(|| text.to_owned())
}

#[cfg(test)]
impl Reader {
    pub(crate) fn mocked() -> (Self, alloy::transports::mock::Asserter) {
        let rpc = alloy::transports::mock::Asserter::new();
        let provider =
            alloy::providers::ProviderBuilder::default().connect_mocked_client(rpc.clone());
        (Self { provider }, rpc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_accepts_dynamic_strings_and_right_padded_legacy_words() {
        let name = metadata::<Token::nameCall>;
        let data = Token::nameCall::abi_encode_returns(&"测试代币".to_owned());
        assert_eq!(name(&data).as_deref(), Some("测试代币"));
        let mut word = [0u8; 32];
        word[..4].copy_from_slice(b"TEST");
        assert_eq!(name(&word).as_deref(), Some("TEST"));
        assert_eq!(name(&[b'x'; 32]).unwrap().len(), 32);

        word[1] = 0;
        assert_eq!(name(&word), None);
        assert_eq!(name(&[0xff; 32]), None);
        assert_eq!(name(&[0; 32]), None);
        assert_eq!(name(&data[..32]), None); // A truncated offset isn't text.
        assert_eq!(name(&data[..65]), None);
        assert_eq!(name(&[]), None);
    }

    #[test]
    fn numeric_decoding_preserves_zero_and_rejects_dirty_or_extra_words() {
        assert_eq!(decode::<Token::decimalsCall>(&[0; 32]), Ok(0));
        assert_eq!(decode::<Token::totalSupplyCall>(&[0xff; 32]), Ok(U256::MAX));
        assert!(decode::<Token::decimalsCall>(&[0xff; 32]).is_err());
        assert!(decode::<Token::balanceOfCall>(&[0; 64]).is_err());
        assert!(decode::<Token::balanceOfCall>(&[]).is_err());
        let two = U256::from(2).to_be_bytes::<32>();
        assert!(decode::<Token::supportsInterfaceCall>(&two).is_err());
    }

    #[test]
    fn only_http_endpoints_are_allowed_and_debug_omits_credentials() {
        for url in ["", "not a url", "file:///tmp/node", "ws://localhost:8545"] {
            assert_eq!(Reader::new(url).unwrap_err(), ReadError::InvalidUrl);
        }
        let reader = Reader::new("https://example.org/private-key").unwrap();
        assert!(!format!("{reader:?}").contains("private-key"));
    }

    #[tokio::test]
    async fn optional_queries_keep_rpc_failures_distinct_from_reverts() {
        let (reader, rpc) = Reader::mocked();
        let token = Address::ZERO;
        rpc.push_failure_msg("execution reverted");
        assert_eq!(reader.decimals(token, 10).await, Ok(None));
        rpc.push_failure_msg("execution reverted");
        assert_eq!(
            reader.total_supply(token, 10).await,
            Err(ReadError::Reverted("totalSupply()"))
        );
        rpc.push_failure_msg("rate limit exceeded for private-key");
        let error = reader.symbol(token, 10).await.unwrap_err();
        assert!(matches!(
            error,
            ReadError::Rpc {
                method: "symbol()",
                ..
            }
        ));
        assert!(!format!("{error:?} {error}").contains("private-key"));

        // An empty mock queue causes a transport failure.
        assert_eq!(
            reader.decimals(token, 10).await,
            Err(ReadError::Transport("decimals()"))
        );
    }

    #[tokio::test]
    async fn erc165_rejects_catch_all_and_conflicting_responses() {
        let (reader, rpc) = Reader::mocked();
        let yes = Bytes::from(Token::supportsInterfaceCall::abi_encode_returns(&true));
        let no = Bytes::from(Token::supportsInterfaceCall::abi_encode_returns(&false));
        rpc.push_success(&yes);
        rpc.push_success(&yes);
        assert_eq!(reader.declared_protocol(Address::ZERO, 10).await, Ok(None));
        for answer in [&yes, &no, &yes, &yes] {
            rpc.push_success(answer);
        }
        assert_eq!(
            reader.declared_protocol(Address::ZERO, 10).await,
            Ok(Some(Protocol::Unknown))
        );
    }

    #[tokio::test]
    async fn absent_code_stops_info_before_any_contract_calls() {
        let (reader, rpc) = Reader::mocked();
        rpc.push_success(&Bytes::new());
        let token = Address::ZERO;
        assert_eq!(
            reader.info(token, 10).await,
            Err(ReadError::NoCode { token, block: 10 })
        );
    }
}
