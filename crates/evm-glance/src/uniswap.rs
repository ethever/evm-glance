//! Read-only bindings for Uniswap V2 pairs and V3 pools.
//!
//! Use [Reader::uniswap_v2] or [Reader::uniswap_v3] for an overview, or
//! pass an individual [V2Pair] or [V3Pool] call to [Reader::call]. These
//! reads describe the supplied contract at one block. They do not verify
//! that a particular factory deployed it.
//!
//! ```no_run
//! # use evm_glance::{Address, ReadError, Reader};
//! use evm_glance::uniswap::V3Pool;
//!
//! # async fn read(reader: &Reader, pool: Address, block: u64) -> Result<(), ReadError> {
//! let slot = reader.call(pool, V3Pool::slot0Call {}, block).await?;
//! println!("tick {}  sqrtPriceX96 {}", slot.tick, slot.sqrtPriceX96);
//! # Ok(())
//! # }
//! ```

use crate::{Address, ReadError, Reader, U256, reader::optional};

// Keep the wire widths here so Reader::call rejects out-of-range values
// before we widen them for the overview and the shared amount formatter.
// https://github.com/Uniswap/v2-core/blob/master/contracts/interfaces/IUniswapV2Pair.sol
// https://github.com/Uniswap/v3-core/blob/main/contracts/interfaces/pool/IUniswapV3PoolImmutables.sol
// https://github.com/Uniswap/v3-core/blob/main/contracts/interfaces/pool/IUniswapV3PoolState.sol
alloy::sol! {
    interface V2Pair {
        function factory() external view returns (address);
        function token0() external view returns (address);
        function token1() external view returns (address);
        function getReserves() external view returns (
            uint112 reserve0, uint112 reserve1, uint32 blockTimestampLast
        );
        function price0CumulativeLast() external view returns (uint256);
        function price1CumulativeLast() external view returns (uint256);
        function kLast() external view returns (uint256);
        function MINIMUM_LIQUIDITY() external pure returns (uint256);

        function name() external pure returns (string);
        function symbol() external pure returns (string);
        function decimals() external pure returns (uint8);
        function totalSupply() external view returns (uint256);
        function balanceOf(address owner) external view returns (uint256);
        function allowance(address owner, address spender) external view returns (uint256);
        function nonces(address owner) external view returns (uint256);
        function DOMAIN_SEPARATOR() external view returns (bytes32);
        function PERMIT_TYPEHASH() external pure returns (bytes32);
    }

    interface V3Pool {
        function factory() external view returns (address);
        function token0() external view returns (address);
        function token1() external view returns (address);
        function fee() external view returns (uint24);
        function tickSpacing() external view returns (int24);
        function maxLiquidityPerTick() external view returns (uint128);
        function slot0() external view returns (
            uint160 sqrtPriceX96, int24 tick, uint16 observationIndex,
            uint16 observationCardinality, uint16 observationCardinalityNext,
            uint8 feeProtocol, bool unlocked
        );
        function liquidity() external view returns (uint128);
        function feeGrowthGlobal0X128() external view returns (uint256);
        function feeGrowthGlobal1X128() external view returns (uint256);
        function protocolFees() external view returns (uint128 token0, uint128 token1);

        function ticks(int24 tick) external view returns (
            uint128 liquidityGross, int128 liquidityNet,
            uint256 feeGrowthOutside0X128, uint256 feeGrowthOutside1X128,
            int56 tickCumulativeOutside, uint160 secondsPerLiquidityOutsideX128,
            uint32 secondsOutside, bool initialized
        );
        function tickBitmap(int16 wordPosition) external view returns (uint256);
        function positions(bytes32 key) external view returns (
            uint128 liquidity, uint256 feeGrowthInside0LastX128,
            uint256 feeGrowthInside1LastX128, uint128 tokensOwed0, uint128 tokensOwed1
        );
        function observations(uint256 index) external view returns (
            uint32 blockTimestamp, int56 tickCumulative,
            uint160 secondsPerLiquidityCumulativeX128, bool initialized
        );
    }
}

/// An underlying token and its optional ERC-20 responses at the pool's block.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PoolToken {
    pub address: Address,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    /// Raw balanceOf(pool). This can differ from a V2 pair's stored reserve.
    pub balance: Option<U256>,
}

/// A V2 pair's stored reserves, price accumulators and liquidity provider (LP) token.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UniswapV2 {
    pub factory: Address,
    pub token0: PoolToken,
    pub token1: PoolToken,
    /// Raw token0 units from getReserves().
    pub reserve0: U256,
    /// Raw token1 units from getReserves().
    pub reserve1: U256,
    /// Last reserve update time in seconds modulo 2^32.
    pub block_timestamp_last: u32,
    pub price0_cumulative_last: U256,
    pub price1_cumulative_last: U256,
    pub k_last: U256,
    /// Name of the LP token issued by this pair.
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    /// Total LP supply in raw LP units.
    pub total_supply: U256,
    /// LP units held by the pair itself.
    pub self_balance: Option<U256>,
}

/// A V3 pool's configuration, slot0 and fee state, preserving all integer bits.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UniswapV3 {
    pub factory: Address,
    pub token0: PoolToken,
    pub token1: PoolToken,
    /// Swap fee in millionths, e.g. 3000 for 0.3%.
    pub fee: u32,
    pub tick_spacing: i32,
    pub max_liquidity_per_tick: U256,
    /// Q64.96 square root of the price in token1 base units per token0 base unit.
    pub sqrt_price_x96: U256,
    pub tick: i32,
    pub observation_index: u16,
    pub observation_cardinality: u16,
    pub observation_cardinality_next: u16,
    /// Packed protocol fee denominators from slot0().
    pub fee_protocol: u8,
    pub unlocked: bool,
    /// Active in-range liquidity, independent of ERC-20 decimal precision.
    pub liquidity: U256,
    pub fee_growth_global0_x128: U256,
    pub fee_growth_global1_x128: U256,
    /// Accrued protocol fees in raw token0 units.
    pub protocol_fees0: U256,
    /// Accrued protocol fees in raw token1 units.
    pub protocol_fees1: U256,
}

impl Reader {
    /// Read a V2 pair and both underlying tokens at `block`. The pair's core
    /// getters and total supply must succeed. Optional metadata and balances
    /// may revert or fail to decode. RPC failures propagate for endpoint retry.
    pub async fn uniswap_v2(&self, pair: Address, block: u64) -> Result<UniswapV2, ReadError> {
        let (
            factory,
            token0,
            token1,
            reserves,
            price0_cumulative_last,
            price1_cumulative_last,
            k_last,
            total_supply,
        ) = tokio::try_join!(
            self.call(pair, V2Pair::factoryCall {}, block),
            self.call(pair, V2Pair::token0Call {}, block),
            self.call(pair, V2Pair::token1Call {}, block),
            self.call(pair, V2Pair::getReservesCall {}, block),
            self.call(pair, V2Pair::price0CumulativeLastCall {}, block),
            self.call(pair, V2Pair::price1CumulativeLastCall {}, block),
            self.call(pair, V2Pair::kLastCall {}, block),
            self.total_supply(pair, block),
        )?;

        // The pair itself is the LP token. Its precision is independent of
        // either underlying token and applies only to LP quantities.
        let (token0, token1, lp) = tokio::try_join!(
            self.pool_token(token0, pair, block),
            self.pool_token(token1, pair, block),
            self.pool_token(pair, pair, block),
        )?;
        Ok(UniswapV2 {
            factory,
            token0,
            token1,
            reserve0: U256::from(reserves.reserve0),
            reserve1: U256::from(reserves.reserve1),
            block_timestamp_last: reserves.blockTimestampLast,
            price0_cumulative_last,
            price1_cumulative_last,
            k_last,
            name: lp.name,
            symbol: lp.symbol,
            decimals: lp.decimals,
            total_supply,
            self_balance: lp.balance,
        })
    }

    /// Read all V3 immutable and unkeyed state getters at `block`. Optional
    /// token fields follow the same error policy as [Self::uniswap_v2].
    pub async fn uniswap_v3(&self, pool: Address, block: u64) -> Result<UniswapV3, ReadError> {
        let (
            factory,
            token0,
            token1,
            fee,
            tick_spacing,
            max_liquidity_per_tick,
            slot,
            liquidity,
            fee_growth_global0_x128,
            fee_growth_global1_x128,
            fees,
        ) = tokio::try_join!(
            self.call(pool, V3Pool::factoryCall {}, block),
            self.call(pool, V3Pool::token0Call {}, block),
            self.call(pool, V3Pool::token1Call {}, block),
            self.call(pool, V3Pool::feeCall {}, block),
            self.call(pool, V3Pool::tickSpacingCall {}, block),
            self.call(pool, V3Pool::maxLiquidityPerTickCall {}, block),
            self.call(pool, V3Pool::slot0Call {}, block),
            self.call(pool, V3Pool::liquidityCall {}, block),
            self.call(pool, V3Pool::feeGrowthGlobal0X128Call {}, block),
            self.call(pool, V3Pool::feeGrowthGlobal1X128Call {}, block),
            self.call(pool, V3Pool::protocolFeesCall {}, block),
        )?;
        let (token0, token1) = tokio::try_join!(
            self.pool_token(token0, pool, block),
            self.pool_token(token1, pool, block),
        )?;
        Ok(UniswapV3 {
            factory,
            token0,
            token1,
            fee: fee.to(),
            tick_spacing: tick_spacing.as_i32(),
            max_liquidity_per_tick: U256::from(max_liquidity_per_tick),
            sqrt_price_x96: U256::from(slot.sqrtPriceX96),
            tick: slot.tick.as_i32(),
            observation_index: slot.observationIndex,
            observation_cardinality: slot.observationCardinality,
            observation_cardinality_next: slot.observationCardinalityNext,
            fee_protocol: slot.feeProtocol,
            unlocked: slot.unlocked,
            liquidity: U256::from(liquidity),
            fee_growth_global0_x128,
            fee_growth_global1_x128,
            protocol_fees0: U256::from(fees.token0),
            protocol_fees1: U256::from(fees.token1),
        })
    }

    async fn pool_token(
        &self,
        address: Address,
        pool: Address,
        block: u64,
    ) -> Result<PoolToken, ReadError> {
        let (name, symbol, decimals, balance) = tokio::try_join!(
            self.name(address, block),
            self.symbol(address, block),
            self.decimals(address, block),
            optional(self.balance_of(address, pool, block)),
        )?;
        Ok(PoolToken {
            address,
            name,
            symbol,
            decimals,
            balance,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy::{primitives::Bytes, sol_types::SolValue};

    #[tokio::test]
    async fn v2_reserves_require_two_uint112s_and_a_uint32() {
        let (reader, rpc) = Reader::mocked();
        let max = (1u128 << 112) - 1;
        // Encode with wider types so invalid high bits reach the decoder.
        for data in [
            (max, 0u128, u32::MAX).abi_encode(),
            (max + 1, 0u128, u32::MAX).abi_encode(),
            (0u128, max, 1u64 << 32).abi_encode(),
            (0u128, max).abi_encode(),
        ] {
            rpc.push_success(&Bytes::from(data));
        }
        let reserves = || reader.call(Address::ZERO, V2Pair::getReservesCall {}, 10);
        let valid = reserves().await.unwrap();
        assert_eq!(U256::from(valid.reserve0), U256::from(max));
        assert!(valid.reserve1.is_zero());
        assert_eq!(valid.blockTimestampLast, u32::MAX);
        for _ in 0..3 {
            assert!(matches!(
                reserves().await,
                Err(ReadError::Decode("getReserves()"))
            ));
        }
    }

    #[tokio::test]
    async fn v3_slot_preserves_large_prices_and_requires_sign_extension() {
        let (reader, rpc) = Reader::mocked();
        let price = (U256::from(1) << 159usize) + U256::from(1);
        let encode = |tick: i32| (price, tick, 2u16, 3u16, 4u16, 0x54u16, true).abi_encode();
        rpc.push_success(&Bytes::from(encode(-887_272)));
        // Low 24 bits suggest -1, but the upper 29 bytes lack sign extension.
        rpc.push_success(&Bytes::from(encode(0xff_ffff)));
        let slot = || reader.call(Address::ZERO, V3Pool::slot0Call {}, 10);
        let valid = slot().await.unwrap();
        assert_eq!(U256::from(valid.sqrtPriceX96), price);
        assert_eq!(valid.tick.as_i32(), -887_272);
        assert_eq!(valid.feeProtocol, 0x54);
        assert!(valid.unlocked);
        assert!(matches!(slot().await, Err(ReadError::Decode("slot0()"))));
    }

    #[tokio::test]
    async fn pool_token_keeps_zero_and_propagates_rpc_failures() {
        let (reader, rpc) = Reader::mocked();
        let token = Address::repeat_byte(1);
        let pool = Address::repeat_byte(2);
        let push_metadata = || {
            rpc.push_failure_msg("execution reverted");
            rpc.push_success(&Bytes::new());
            rpc.push_success(&Bytes::from(0u16.abi_encode()));
        };
        push_metadata();
        rpc.push_success(&Bytes::from(U256::ZERO.abi_encode()));
        let result = reader.pool_token(token, pool, 10).await.unwrap();
        assert_eq!(result.address, token);
        assert_eq!((result.name, result.symbol), (None, None));
        assert_eq!(result.decimals, Some(0));
        assert_eq!(result.balance, Some(U256::ZERO));

        push_metadata();
        rpc.push_failure_msg("rate limited");
        assert!(matches!(
            reader.pool_token(token, pool, 10).await,
            Err(ReadError::Rpc {
                method: "balanceOf(address)",
                ..
            })
        ));
    }
}
