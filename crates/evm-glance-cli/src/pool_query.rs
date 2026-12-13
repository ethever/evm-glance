//! Typed pool getters. All dependent reads stay on the same endpoint and block.
use evm_glance::{
    Address, ReadError, Reader, U256,
    uniswap::{V2Pair, V3Pool},
};
use serde::Serialize;

use crate::{
    query::{self, Answer, ReadOptions},
    template::Template,
    view::{self, Field, Value},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PoolQuery {
    Info(Template),
    Factory,
    Token0,
    Token1,
    Reserves,
    Reserve0,
    Reserve1,
    BlockTimestampLast,
    Price0CumulativeLast,
    Price1CumulativeLast,
    KLast,
    MinimumLiquidity,
    DomainSeparator,
    PermitTypehash,
    Nonces(Address),
    Fee,
    TickSpacing,
    MaxLiquidityPerTick,
    Slot0,
    SqrtPriceX96,
    Tick,
    Liquidity,
    FeeGrowthGlobal0X128,
    FeeGrowthGlobal1X128,
    ProtocolFees,
    Ticks(i32),
    TickBitmap(i16),
    Positions([u8; 32]),
    Observations(U256),
}

impl PoolQuery {
    pub fn parse(template: Template, args: &[String]) -> Result<Option<Self>, String> {
        let Some((name, rest)) = args.split_first() else {
            return Ok(Some(Self::Info(template)));
        };
        let lower = name.to_ascii_lowercase();
        let result = match (lower.as_str(), rest) {
            ("info", []) => Self::Info(template),
            ("factory", []) => Self::Factory,
            ("token0", []) => Self::Token0,
            ("token1", []) => Self::Token1,
            ("getreserves", []) => Self::Reserves,
            ("reserve0", []) => Self::Reserve0,
            ("reserve1", []) => Self::Reserve1,
            ("blocktimestamplast", []) => Self::BlockTimestampLast,
            ("price0cumulativelast", []) => Self::Price0CumulativeLast,
            ("price1cumulativelast", []) => Self::Price1CumulativeLast,
            ("klast", []) => Self::KLast,
            ("minimum_liquidity", []) => Self::MinimumLiquidity,
            ("domain_separator", []) => Self::DomainSeparator,
            ("permit_typehash", []) => Self::PermitTypehash,
            ("nonces", [owner]) => Self::Nonces(query::address(owner)?),
            ("fee", []) => Self::Fee,
            ("tickspacing", []) => Self::TickSpacing,
            ("maxliquiditypertick", []) => Self::MaxLiquidityPerTick,
            ("slot0", []) => Self::Slot0,
            ("sqrtpricex96", []) => Self::SqrtPriceX96,
            ("tick", []) => Self::Tick,
            ("liquidity", []) => Self::Liquidity,
            ("feegrowthglobal0x128", []) => Self::FeeGrowthGlobal0X128,
            ("feegrowthglobal1x128", []) => Self::FeeGrowthGlobal1X128,
            ("protocolfees", []) => Self::ProtocolFees,
            ("ticks", [tick]) => Self::Ticks(signed(tick, 24)?),
            ("tickbitmap", [word]) => Self::TickBitmap(signed(word, 16)? as i16),
            ("positions", [key]) => {
                let hex = key
                    .strip_prefix("0x")
                    .or_else(|| key.strip_prefix("0X"))
                    .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                    .ok_or("positions KEY expects a 32-byte 0x-prefixed key")?;
                Self::Positions(
                    U256::from_str_radix(hex, 16)
                        .map_err(|_| "invalid position key")?
                        .to_be_bytes(),
                )
            }
            ("observations", [index]) => Self::Observations(query::token_id(index)?),
            _ => return Ok(None),
        };
        if !template
            .getters()
            .iter()
            .any(|(field, _)| *field == result.field())
        {
            return Err(format!(
                "{} has no {} getter; use evg templates {}",
                template.name(),
                name,
                template.name()
            ));
        }
        Ok(Some(result))
    }

    pub fn field(self) -> &'static str {
        match self {
            Self::Info(_) => "info",
            Self::Factory => "factory",
            Self::Token0 => "token0",
            Self::Token1 => "token1",
            Self::Reserves => "getReserves",
            Self::Reserve0 => "reserve0",
            Self::Reserve1 => "reserve1",
            Self::BlockTimestampLast => "blockTimestampLast",
            Self::Price0CumulativeLast => "price0CumulativeLast",
            Self::Price1CumulativeLast => "price1CumulativeLast",
            Self::KLast => "kLast",
            Self::MinimumLiquidity => "MINIMUM_LIQUIDITY",
            Self::DomainSeparator => "DOMAIN_SEPARATOR",
            Self::PermitTypehash => "PERMIT_TYPEHASH",
            Self::Nonces(_) => "nonces",
            Self::Fee => "fee",
            Self::TickSpacing => "tickSpacing",
            Self::MaxLiquidityPerTick => "maxLiquidityPerTick",
            Self::Slot0 => "slot0",
            Self::SqrtPriceX96 => "sqrtPriceX96",
            Self::Tick => "tick",
            Self::Liquidity => "liquidity",
            Self::FeeGrowthGlobal0X128 => "feeGrowthGlobal0X128",
            Self::FeeGrowthGlobal1X128 => "feeGrowthGlobal1X128",
            Self::ProtocolFees => "protocolFees",
            Self::Ticks(_) => "ticks",
            Self::TickBitmap(_) => "tickBitmap",
            Self::Positions(_) => "positions",
            Self::Observations(_) => "observations",
        }
    }

    pub fn is_info(self) -> bool {
        matches!(self, Self::Info(_))
    }
    pub fn is_group(self) -> bool {
        matches!(
            self,
            Self::Info(_)
                | Self::Reserves
                | Self::Slot0
                | Self::ProtocolFees
                | Self::Ticks(_)
                | Self::Positions(_)
                | Self::Observations(_)
        )
    }
    pub fn is_amount(self) -> bool {
        matches!(self, Self::Reserve0 | Self::Reserve1)
    }
    pub fn uses_decimals(self) -> bool {
        self.is_amount()
            || matches!(
                self,
                Self::Reserves | Self::ProtocolFees | Self::Positions(_)
            )
    }

    pub fn argument(self) -> Option<String> {
        match self {
            Self::Nonces(a) => Some(a.to_string()),
            Self::Ticks(n) => Some(n.to_string()),
            Self::TickBitmap(n) => Some(n.to_string()),
            Self::Positions(key) => Some(format!(
                "0x{}",
                key.iter().map(|n| format!("{n:02x}")).collect::<String>()
            )),
            Self::Observations(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub async fn read(
        self,
        rpc: &Reader,
        pool: Address,
        block: u64,
        options: ReadOptions,
    ) -> Result<Answer, ReadError> {
        let scalar = |raw: String| Answer::Scalar {
            raw,
            decimals: None,
        };
        macro_rules! read {
            ($call:expr) => {
                return Ok(scalar(rpc.call(pool, $call, block).await?.to_string()))
            };
        }
        match self {
            Self::Info(Template::UniswapV2) => {
                Ok(Answer::View(view::v2(rpc.uniswap_v2(pool, block).await?)))
            }
            Self::Info(Template::UniswapV3) => {
                Ok(Answer::View(view::v3(rpc.uniswap_v3(pool, block).await?)))
            }
            Self::Info(_) => unreachable!("pool parser only creates pool overviews"),
            Self::Factory => read!(V2Pair::factoryCall {}),
            Self::Token0 => read!(V2Pair::token0Call {}),
            Self::Token1 => read!(V2Pair::token1Call {}),
            Self::Price0CumulativeLast => read!(V2Pair::price0CumulativeLastCall {}),
            Self::Price1CumulativeLast => read!(V2Pair::price1CumulativeLastCall {}),
            Self::KLast => read!(V2Pair::kLastCall {}),
            Self::MinimumLiquidity => read!(V2Pair::MINIMUM_LIQUIDITYCall {}),
            Self::DomainSeparator => read!(V2Pair::DOMAIN_SEPARATORCall {}),
            Self::PermitTypehash => read!(V2Pair::PERMIT_TYPEHASHCall {}),
            Self::Nonces(owner) => read!(V2Pair::noncesCall { owner }),
            Self::Fee => read!(V3Pool::feeCall {}),
            Self::TickSpacing => read!(V3Pool::tickSpacingCall {}),
            Self::MaxLiquidityPerTick => read!(V3Pool::maxLiquidityPerTickCall {}),
            Self::Liquidity => read!(V3Pool::liquidityCall {}),
            Self::FeeGrowthGlobal0X128 => read!(V3Pool::feeGrowthGlobal0X128Call {}),
            Self::FeeGrowthGlobal1X128 => read!(V3Pool::feeGrowthGlobal1X128Call {}),
            Self::TickBitmap(word_position) => read!(V3Pool::tickBitmapCall {
                wordPosition: word_position
            }),
            Self::Reserves | Self::Reserve0 | Self::Reserve1 | Self::BlockTimestampLast => {
                let value = rpc.call(pool, V2Pair::getReservesCall {}, block).await?;
                if self == Self::BlockTimestampLast {
                    return Ok(scalar(value.blockTimestampLast.to_string()));
                }
                let (d0, d1) = precisions(
                    rpc,
                    pool,
                    block,
                    options.scale,
                    self != Self::Reserve1,
                    self != Self::Reserve0,
                )
                .await?;
                let r0 = U256::from(value.reserve0);
                let r1 = U256::from(value.reserve1);
                match self {
                    Self::Reserve0 => Ok(Answer::Scalar {
                        raw: r0.to_string(),
                        decimals: d0,
                    }),
                    Self::Reserve1 => Ok(Answer::Scalar {
                        raw: r1.to_string(),
                        decimals: d1,
                    }),
                    _ => Ok(Answer::View(vec![
                        Field::new("reserve0", Value::amount(r0, d0)),
                        Field::new("reserve1", Value::amount(r1, d1)),
                        Field::new(
                            "blockTimestampLast",
                            Value::Number(value.blockTimestampLast.into()),
                        ),
                    ])),
                }
            }
            Self::Slot0 | Self::SqrtPriceX96 | Self::Tick => {
                let s = rpc.call(pool, V3Pool::slot0Call {}, block).await?;
                if self == Self::SqrtPriceX96 {
                    return Ok(scalar(s.sqrtPriceX96.to_string()));
                }
                if self == Self::Tick {
                    return Ok(scalar(s.tick.to_string()));
                }
                Ok(Answer::View(vec![
                    Field::new("sqrtPriceX96", Value::raw(s.sqrtPriceX96)),
                    Field::new("tick", Value::Signed(s.tick.as_i32().into())),
                    Field::new("observationIndex", Value::Number(s.observationIndex.into())),
                    Field::new(
                        "observationCardinality",
                        Value::Number(s.observationCardinality.into()),
                    ),
                    Field::new(
                        "observationCardinalityNext",
                        Value::Number(s.observationCardinalityNext.into()),
                    ),
                    Field::new("feeProtocol", Value::Number(s.feeProtocol.into())),
                    Field::new("unlocked", Value::Bool(s.unlocked)),
                ]))
            }
            Self::ProtocolFees => {
                let f = rpc.call(pool, V3Pool::protocolFeesCall {}, block).await?;
                let (d0, d1) = precisions(rpc, pool, block, options.scale, true, true).await?;
                Ok(Answer::View(vec![
                    Field::new("token0", Value::amount(U256::from(f.token0), d0)),
                    Field::new("token1", Value::amount(U256::from(f.token1), d1)),
                ]))
            }
            Self::Ticks(tick) => {
                // Parsing checked int24 before any RPC, so this conversion is exact.
                let t = rpc
                    .call(
                        pool,
                        V3Pool::ticksCall {
                            tick: tick.try_into().expect("checked int24"),
                        },
                        block,
                    )
                    .await?;
                Ok(Answer::View(vec![
                    Field::new("liquidityGross", Value::raw(t.liquidityGross)),
                    Field::new("liquidityNet", Value::raw(t.liquidityNet)),
                    Field::new("feeGrowthOutside0X128", Value::raw(t.feeGrowthOutside0X128)),
                    Field::new("feeGrowthOutside1X128", Value::raw(t.feeGrowthOutside1X128)),
                    Field::new("tickCumulativeOutside", Value::raw(t.tickCumulativeOutside)),
                    Field::new(
                        "secondsPerLiquidityOutsideX128",
                        Value::raw(t.secondsPerLiquidityOutsideX128),
                    ),
                    Field::new("secondsOutside", Value::Number(t.secondsOutside.into())),
                    Field::new("initialized", Value::Bool(t.initialized)),
                ]))
            }
            Self::Positions(key) => {
                let p = rpc
                    .call(pool, V3Pool::positionsCall { key: key.into() }, block)
                    .await?;
                let (d0, d1) = precisions(rpc, pool, block, options.scale, true, true).await?;
                Ok(Answer::View(vec![
                    Field::new("liquidity", Value::raw(p.liquidity)),
                    Field::new(
                        "feeGrowthInside0LastX128",
                        Value::raw(p.feeGrowthInside0LastX128),
                    ),
                    Field::new(
                        "feeGrowthInside1LastX128",
                        Value::raw(p.feeGrowthInside1LastX128),
                    ),
                    Field::new("tokensOwed0", Value::amount(U256::from(p.tokensOwed0), d0)),
                    Field::new("tokensOwed1", Value::amount(U256::from(p.tokensOwed1), d1)),
                ]))
            }
            Self::Observations(index) => {
                let o = rpc
                    .call(pool, V3Pool::observationsCall { index }, block)
                    .await?;
                Ok(Answer::View(vec![
                    Field::new("blockTimestamp", Value::Number(o.blockTimestamp.into())),
                    Field::new("tickCumulative", Value::raw(o.tickCumulative)),
                    Field::new(
                        "secondsPerLiquidityCumulativeX128",
                        Value::raw(o.secondsPerLiquidityCumulativeX128),
                    ),
                    Field::new("initialized", Value::Bool(o.initialized)),
                ]))
            }
        }
    }
}

fn signed(input: &str, bits: u32) -> Result<i32, String> {
    input
        .parse::<i32>()
        .ok()
        .filter(|n| (-(1i32 << (bits - 1))..(1i32 << (bits - 1))).contains(n))
        .ok_or_else(|| format!("expected a signed int{bits} decimal integer, got {input:?}"))
}

async fn precisions(
    rpc: &Reader,
    pool: Address,
    block: u64,
    enabled: bool,
    first: bool,
    second: bool,
) -> Result<(Option<u8>, Option<u8>), ReadError> {
    if !enabled {
        return Ok((None, None));
    }
    tokio::try_join!(
        async {
            if !first {
                return Ok(None);
            }
            let token = rpc.call(pool, V2Pair::token0Call {}, block).await?;
            rpc.decimals(token, block).await
        },
        async {
            if !second {
                return Ok(None);
            }
            let token = rpc.call(pool, V2Pair::token1Call {}, block).await?;
            rpc.decimals(token, block).await
        }
    )
}
