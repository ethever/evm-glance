//! Typed, read-only contract calls at an explicit block height.

use std::{fmt, future::IntoFuture, time::Duration};

use abi::{MultiToken, Token};
use alloy::{
    primitives::{Address, Bytes, U64, U256, keccak256},
    providers::{Provider, RootProvider},
    rpc::types::TransactionRequest,
    sol_types::{SolCall, SolValue},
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

            // Common extensions, outside the ERC-20 interface.
            function owner() external view returns (address);
            function paused() external view returns (bool);
            function cap() external view returns (uint256);
            function version() external view returns (string);
        }

        interface MultiToken {
            function balanceOf(address owner, uint256 id) external view returns (uint256);
            function uri(uint256 id) external view returns (string);
        }
    }
}

/// Token standard inferred from a contract's responses or selected by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Protocol {
    Erc20,
    Erc721,
    Erc1155,
    /// Insufficient or conflicting evidence. As input this requests detection.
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Info {
    pub protocol: Protocol,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    /// Raw units as returned by totalSupply(), including a legitimate zero.
    pub total_supply: Option<U256>,
}

/// Recognized implementation slot layout, independent of the proxy's behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyStyle {
    Erc1967,
    ZeppelinOs,
}

/// A block-pinned [Info] with runtime code size and optional ERC-20 details.
/// Values reflect contract responses and storage, without certifying behavior.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overview {
    pub info: Info,
    /// Runtime bytecode length in bytes at the queried address.
    pub code_size: usize,
    /// Raw token units held by the token contract itself, via balanceOf(token).
    pub self_balance: Option<U256>,
    /// Literal owner() response, including an explicitly returned zero address.
    pub owner: Option<Address>,
    pub paused: Option<bool>,
    /// Raw token units returned by cap().
    pub cap: Option<U256>,
    pub version: Option<String>,
    /// Nonzero address in a recognized direct implementation slot.
    pub implementation: Option<Address>,
    /// Nonzero address in the matching layout's admin slot, if populated.
    pub admin: Option<Address>,
    /// Observed storage layout (`erc1967` or `zeppelinos`).
    pub proxy_style: Option<ProxyStyle>,
    /// An RPC failure prevented one or more extra reads. Unsupported getters
    /// (revert or invalid ABI response) simply leave the relevant field absent.
    pub incomplete: bool,
}

impl Overview {
    fn field<T>(&mut self, result: Result<Option<T>, ReadError>) -> Option<T> {
        result.unwrap_or_else(|_| {
            self.incomplete = true;
            None
        })
    }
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
        self.info_as(token, block, Protocol::Unknown).await
    }

    /// Read metadata using a caller-selected standard. The selection determines
    /// which getters to try and skips protocol detection. A successful read
    /// does not establish compliance. [Protocol::Unknown] uses [Self::info]'s
    /// automatic detection.
    pub async fn info_as(
        &self,
        token: Address,
        block: u64,
        protocol: Protocol,
    ) -> Result<Info, ReadError> {
        Ok(self.base(token, block, protocol).await?.info)
    }

    // Retain the code length and any balance already read for classification.
    async fn base(
        &self,
        token: Address,
        block: u64,
        template: Protocol,
    ) -> Result<Overview, ReadError> {
        let code_size = self.code_at(token, block).await?.len();
        if code_size == 0 {
            return Err(ReadError::NoCode { token, block });
        }

        // ERC-721 enumeration can provide totalSupply(). Skip that probe for
        // ERC-1155, where a collection total would not describe a given ID.
        // Neither template uses ERC-20 decimal precision.
        let (name, symbol, decimals, total_supply, selected) = tokio::try_join!(
            self.name(token, block),
            self.symbol(token, block),
            async {
                match template {
                    Protocol::Unknown | Protocol::Erc20 => self.decimals(token, block).await,
                    Protocol::Erc721 | Protocol::Erc1155 => Ok(None),
                }
            },
            async {
                if template == Protocol::Erc1155 {
                    Ok(None)
                } else {
                    optional(self.total_supply(token, block)).await
                }
            },
            async {
                match template {
                    Protocol::Unknown => self.declared_protocol(token, block).await,
                    protocol => Ok(Some(protocol)),
                }
            },
        )?;

        // ERC-20 makes decimals optional. For older implementations, probe two
        // required getters using the contract's address without assuming a holder.
        let mut self_balance = None;
        let protocol = match selected {
            Some(protocol) => protocol,
            None if total_supply.is_none() => Protocol::Unknown,
            None if decimals.is_some() => Protocol::Erc20,
            None => {
                let (balance, allowance) = tokio::try_join!(
                    optional(self.balance_of(token, token, block)),
                    optional(self.allowance(token, token, token, block)),
                )?;
                if balance.is_some() && allowance.is_some() {
                    self_balance = balance;
                    Protocol::Erc20
                } else {
                    Protocol::Unknown
                }
            }
        };
        Ok(Overview {
            info: Info {
                protocol,
                name,
                symbol,
                decimals,
                total_supply,
            },
            code_size,
            self_balance,
            owner: None,
            paused: None,
            cap: None,
            version: None,
            implementation: None,
            admin: None,
            proxy_style: None,
            incomplete: false,
        })
    }

    /// Fetch [Self::info] and runtime code size. Only ERC-20 candidates get
    /// extra reads. Base metadata errors propagate as in [Self::info], while
    /// RPC failures on the extra reads set [Overview::incomplete].
    pub async fn overview(&self, token: Address, block: u64) -> Result<Overview, ReadError> {
        self.overview_as(token, block, Protocol::Unknown).await
    }

    /// Fetch [Self::info_as] and runtime code size. An explicitly selected
    /// [Protocol::Erc20] also requests the extra reads of [Self::overview],
    /// with the same [Overview::incomplete] flag for partial RPC failures.
    pub async fn overview_as(
        &self,
        token: Address,
        block: u64,
        protocol: Protocol,
    ) -> Result<Overview, ReadError> {
        let mut result = self.base(token, block, protocol).await?;
        if result.info.protocol != Protocol::Erc20 {
            return Ok(result);
        }

        let cached = result.self_balance;
        let (balance, owner, paused, cap, version, ()) = tokio::join!(
            async {
                match cached {
                    Some(_) => Ok(cached),
                    None => optional(self.balance_of(token, token, block)).await,
                }
            },
            optional(self.call(token, Token::ownerCall {}, block)),
            optional(self.call(token, Token::pausedCall {}, block)),
            optional(self.call(token, Token::capCall {}, block)),
            optional(self.raw(token, Token::versionCall {}, block)),
            self.read_proxy(token, block, &mut result),
        );
        result.self_balance = result.field(balance);
        result.owner = result.field(owner);
        result.paused = result.field(paused);
        result.cap = result.field(cap);
        result.version = result
            .field(version)
            .and_then(|data| metadata::<Token::versionCall>(&data));
        Ok(result)
    }

    async fn read_proxy(&self, token: Address, block: u64, result: &mut Overview) {
        // ERC-1967 uses keccak256(label) - 1. The older layout uses the hash directly.
        // https://eips.ethereum.org/EIPS/eip-1967
        // https://github.com/OpenZeppelin/openzeppelin-upgrades/blob/master/packages/core/src/eip-1967.ts
        for (style, implementation, admin, offset) in [
            (
                ProxyStyle::Erc1967,
                "eip1967.proxy.implementation",
                "eip1967.proxy.admin",
                1,
            ),
            (
                ProxyStyle::ZeppelinOs,
                "org.zeppelinos.proxy.implementation",
                "org.zeppelinos.proxy.admin",
                0,
            ),
        ] {
            let slot = |label: &str| U256::from_be_bytes(keccak256(label).0) - U256::from(offset);
            let address = self.slot_address(token, slot(implementation), block).await;
            if let Some(address) = result.field(address) {
                result.implementation = Some(address);
                result.proxy_style = Some(style);
                // Avoid reading unrelated admin slots or mixing the two layouts.
                result.admin = result.field(self.slot_address(token, slot(admin), block).await);
                break;
            }
        }
    }

    async fn slot_address(
        &self,
        token: Address,
        slot: U256,
        block: u64,
    ) -> Result<Option<Address>, ReadError> {
        // Preserve the wire length. A numeric storage value would silently
        // left-pad a truncated response into a plausible address.
        let method = "eth_getStorageAt";
        let params = (token, slot, U64::from(block));
        let word: Bytes = request(method, self.provider.raw_request(method.into(), params)).await?;
        if word.len() != 32 {
            return Ok(None);
        }
        Ok(Address::abi_decode_validate(&word)
            .ok()
            .filter(|a| !a.is_zero()))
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
pub(crate) async fn optional<T>(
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

    fn push_base(rpc: &alloy::transports::mock::Asserter, decimals: Option<u8>) {
        for bytes in [
            vec![0x60, 0x00],
            "Token".abi_encode(),
            "TKN".abi_encode(),
            decimals
                .as_ref()
                .map(Token::decimalsCall::abi_encode_returns)
                .unwrap_or_default(),
            U256::from(100).abi_encode(),
            false.abi_encode(), // No ERC-165 declaration.
        ] {
            rpc.push_success(&Bytes::from(bytes));
        }
    }

    #[tokio::test]
    async fn explicit_metadata_skips_detection_and_unrelated_getters() {
        for protocol in [Protocol::Erc20, Protocol::Erc721, Protocol::Erc1155] {
            let (reader, rpc) = Reader::mocked();
            rpc.push_success(&Bytes::from_static(&[0x60, 0x00]));
            rpc.push_success(&Bytes::from("Example".abi_encode()));
            rpc.push_failure_msg("execution reverted"); // optional symbol()
            if protocol == Protocol::Erc20 {
                // Missing decimals must not trigger balance and allowance probes.
                rpc.push_success(&Bytes::new());
            }
            let supply = (protocol != Protocol::Erc1155).then_some(U256::from(1_000));
            if let Some(supply) = supply {
                rpc.push_success(&Bytes::from(supply.abi_encode()));
            }
            // An extra RPC here would exhaust the mock, failing the query.
            let info = reader.info_as(Address::ZERO, 10, protocol).await.unwrap();
            assert_eq!(info.protocol, protocol);
            assert_eq!(info.name.as_deref(), Some("Example"));
            assert_eq!((info.symbol, info.decimals), (None, None));
            assert_eq!(info.total_supply, supply);
            assert!(rpc.read_q().is_empty());
        }
    }

    #[tokio::test]
    async fn overview_reuses_classification_balance_and_reads_legacy_layout() {
        let (reader, rpc) = Reader::mocked();
        push_base(&rpc, None);
        let implementation = Address::repeat_byte(1);
        let admin = Address::repeat_byte(2);
        let mut version = [0; 32];
        version[..2].copy_from_slice(b"v1");
        for bytes in [
            U256::from(7).abi_encode(), // balance and allowance for classification
            U256::ZERO.abi_encode(),
            Address::ZERO.abi_encode(),
            false.abi_encode(),
            vec![], // unsupported cap()
            version.to_vec(),
            Address::ZERO.abi_encode(), // empty ERC-1967 slot
            implementation.abi_encode(),
            admin.abi_encode(),
        ] {
            rpc.push_success(&Bytes::from(bytes));
        }
        let result = reader.overview(Address::repeat_byte(3), 10).await.unwrap();
        assert_eq!(result.info.protocol, Protocol::Erc20);
        assert_eq!(result.code_size, 2);
        assert_eq!(result.self_balance, Some(U256::from(7)));
        assert_eq!(result.owner, Some(Address::ZERO));
        assert_eq!(result.paused, Some(false));
        assert_eq!(result.cap, None);
        assert_eq!(result.version.as_deref(), Some("v1"));
        assert_eq!(result.proxy_style, Some(ProxyStyle::ZeppelinOs));
        assert_eq!(result.implementation, Some(implementation));
        assert_eq!(result.admin, Some(admin));
        assert!(!result.incomplete);
        assert!(rpc.read_q().is_empty());
    }

    #[tokio::test]
    async fn overview_keeps_other_fields_after_rpc_failure() {
        let (reader, rpc) = Reader::mocked();
        push_base(&rpc, Some(6));
        rpc.push_success(&Bytes::from(U256::ZERO.abi_encode()));
        rpc.push_failure_msg("rate limit exceeded");
        rpc.push_success(&Bytes::from(U256::from(2).abi_encode())); // invalid boolean
        rpc.push_failure_msg("execution reverted");
        rpc.push_success(&Bytes::from("2".abi_encode()));
        let implementation = Address::repeat_byte(4);
        rpc.push_success(&implementation.into_word());
        rpc.push_success(&Address::ZERO.into_word());

        let result = reader.overview(Address::ZERO, 10).await.unwrap();
        assert!(result.incomplete);
        assert_eq!(result.info.symbol.as_deref(), Some("TKN"));
        assert_eq!(result.self_balance, Some(U256::ZERO));
        assert_eq!(result.owner, None);
        assert_eq!(result.paused, None);
        assert_eq!(result.cap, None);
        assert_eq!(result.version.as_deref(), Some("2"));
        assert_eq!(result.proxy_style, Some(ProxyStyle::Erc1967));
        assert_eq!(result.implementation, Some(implementation));
        assert_eq!(result.admin, None);
    }

    #[tokio::test]
    async fn storage_addresses_require_one_clean_nonzero_word() {
        let (reader, rpc) = Reader::mocked();
        for word in [vec![0; 32], vec![1; 20], vec![1; 32], vec![1; 64]] {
            rpc.push_success(&Bytes::from(word));
            assert_eq!(
                reader.slot_address(Address::ZERO, U256::ZERO, 10).await,
                Ok(None)
            );
        }
    }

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
