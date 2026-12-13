//! Typed fields for nested contract responses. The cache retains types and
//! decimal precision so the same read can be rendered in any display unit.
use evm_glance::{Address, AmountFormat, PoolToken, U256, UniswapV2, UniswapV3};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

#[derive(Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: Value,
}

impl Field {
    pub fn new(name: impl Into<String>, value: Value) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Value {
    Text(String),
    Address(Address),
    Number(u64),
    Signed(i64),
    Bool(bool),
    /// Exact integer or fixed-point encoding with no ERC-20 unit conversion.
    Raw(String),
    /// The precision belongs to this specific token, even within a tuple.
    Amount {
        raw: U256,
        decimals: Option<u8>,
    },
    Missing,
    Object(Vec<Field>),
}

impl Value {
    pub fn raw(value: impl ToString) -> Self {
        Self::Raw(value.to_string())
    }

    pub fn amount(raw: U256, decimals: Option<u8>) -> Self {
        Self::Amount { raw, decimals }
    }

    /// Use decimal strings for wide integers. JSON consumers may otherwise
    /// round even an exact on-chain integer during parsing.
    pub fn json(&self) -> Json {
        match self {
            Self::Text(v) | Self::Raw(v) => Json::String(v.clone()),
            Self::Address(v) => Json::String(v.to_string()),
            Self::Number(v) => Json::from(*v),
            Self::Signed(v) => Json::from(*v),
            Self::Bool(v) => Json::Bool(*v),
            Self::Amount { raw, .. } => Json::String(raw.to_string()),
            Self::Missing => Json::Null,
            Self::Object(fields) => json(fields),
        }
    }

    /// Return an unstyled scalar. Escaping contract text belongs to the
    /// terminal renderer so JSON can preserve the original string.
    pub fn display(&self, unit: AmountFormat) -> Option<String> {
        match self {
            Self::Text(v) | Self::Raw(v) => Some(v.clone()),
            Self::Address(v) => Some(v.to_string()),
            Self::Number(v) => Some(v.to_string()),
            Self::Signed(v) => Some(v.to_string()),
            Self::Bool(v) => Some(v.to_string()),
            Self::Amount { raw, decimals } => unit.format(*raw, *decimals).ok(),
            Self::Missing | Self::Object(_) => None,
        }
    }
}

pub fn json(fields: &[Field]) -> Json {
    fields
        .iter()
        .map(|f| (f.name.clone(), f.value.json()))
        .collect()
}

/// Preserve declaration order and qualify tuple members for the table.
pub fn rows(fields: &[Field]) -> Vec<(String, &Value)> {
    fn append<'a>(fields: &'a [Field], prefix: &str, out: &mut Vec<(String, &'a Value)>) {
        for field in fields {
            let name = format!("{prefix}{}", field.name);
            match &field.value {
                Value::Object(children) => append(children, &format!("{name}."), out),
                value => out.push((name, value)),
            }
        }
    }
    let mut result = Vec::new();
    append(fields, "", &mut result);
    result
}

fn precision(decimals: Option<u8>) -> Value {
    decimals.map_or(Value::Missing, |n| Value::Number(n.into()))
}

fn balance(raw: Option<U256>, decimals: Option<u8>) -> Value {
    raw.map_or(Value::Missing, |n| Value::amount(n, decimals))
}

fn token(t: PoolToken) -> Value {
    Value::Object(vec![
        Field::new("address", Value::Address(t.address)),
        Field::new("name", t.name.map_or(Value::Missing, Value::Text)),
        Field::new("symbol", t.symbol.map_or(Value::Missing, Value::Text)),
        Field::new("decimals", precision(t.decimals)),
        Field::new("balance", balance(t.balance, t.decimals)),
    ])
}

pub fn v2(pair: UniswapV2) -> Vec<Field> {
    // Stored reserves belong to their underlying tokens. Supply and the
    // pair's own LP balance use the LP contract's independent precision.
    let reserves = Value::Object(vec![
        Field::new(
            "reserve0",
            Value::amount(pair.reserve0, pair.token0.decimals),
        ),
        Field::new(
            "reserve1",
            Value::amount(pair.reserve1, pair.token1.decimals),
        ),
        Field::new(
            "blockTimestampLast",
            Value::Number(pair.block_timestamp_last.into()),
        ),
    ]);
    vec![
        Field::new("factory", Value::Address(pair.factory)),
        Field::new("token0", token(pair.token0)),
        Field::new("token1", token(pair.token1)),
        Field::new("getReserves", reserves),
        Field::new("name", pair.name.map_or(Value::Missing, Value::Text)),
        Field::new("symbol", pair.symbol.map_or(Value::Missing, Value::Text)),
        Field::new("decimals", precision(pair.decimals)),
        Field::new(
            "totalSupply",
            Value::amount(pair.total_supply, pair.decimals),
        ),
        Field::new("balanceOfSelf", balance(pair.self_balance, pair.decimals)),
        Field::new(
            "price0CumulativeLast",
            Value::raw(pair.price0_cumulative_last),
        ),
        Field::new(
            "price1CumulativeLast",
            Value::raw(pair.price1_cumulative_last),
        ),
        Field::new("kLast", Value::raw(pair.k_last)),
    ]
}

pub fn v3(pool: UniswapV3) -> Vec<Field> {
    // The two protocol fees are token amounts. Preserve the native encoding
    // of liquidity, sqrtPriceX96 and Q128.128 growth accumulators.
    let fees = Value::Object(vec![
        Field::new(
            "token0",
            Value::amount(pool.protocol_fees0, pool.token0.decimals),
        ),
        Field::new(
            "token1",
            Value::amount(pool.protocol_fees1, pool.token1.decimals),
        ),
    ]);
    let slot = Value::Object(vec![
        Field::new("sqrtPriceX96", Value::raw(pool.sqrt_price_x96)),
        Field::new("tick", Value::Signed(pool.tick.into())),
        Field::new(
            "observationIndex",
            Value::Number(pool.observation_index.into()),
        ),
        Field::new(
            "observationCardinality",
            Value::Number(pool.observation_cardinality.into()),
        ),
        Field::new(
            "observationCardinalityNext",
            Value::Number(pool.observation_cardinality_next.into()),
        ),
        Field::new("feeProtocol", Value::Number(pool.fee_protocol.into())),
        Field::new("unlocked", Value::Bool(pool.unlocked)),
    ]);
    vec![
        Field::new("factory", Value::Address(pool.factory)),
        Field::new("token0", token(pool.token0)),
        Field::new("token1", token(pool.token1)),
        Field::new("fee", Value::Number(pool.fee.into())),
        Field::new("tickSpacing", Value::Signed(pool.tick_spacing.into())),
        Field::new(
            "maxLiquidityPerTick",
            Value::raw(pool.max_liquidity_per_tick),
        ),
        Field::new("slot0", slot),
        Field::new("liquidity", Value::raw(pool.liquidity)),
        Field::new(
            "feeGrowthGlobal0X128",
            Value::raw(pool.fee_growth_global0_x128),
        ),
        Field::new(
            "feeGrowthGlobal1X128",
            Value::raw(pool.fee_growth_global1_x128),
        ),
        Field::new("protocolFees", fees),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_fields_preserve_types_precision_and_declaration_order() {
        let fields = vec![
            Field::new(
                "token0",
                Value::Object(vec![
                    Field::new("balance", Value::amount(U256::from(12_500_000), Some(6))),
                    Field::new("symbol", Value::Missing),
                ]),
            ),
            Field::new("feeGrowthGlobal0X128", Value::raw(U256::MAX)),
            Field::new("tick", Value::Signed(-1)),
            Field::new("unlocked", Value::Bool(false)),
        ];
        let bytes = serde_json::to_vec(&fields).unwrap();
        let cached: Vec<Field> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            json(&cached),
            serde_json::json!({
                "token0": {"balance": "12500000", "symbol": null},
                "feeGrowthGlobal0X128": U256::MAX.to_string(),
                "tick": -1,
                "unlocked": false,
            })
        );

        let table = rows(&cached);
        assert_eq!(table[0].0, "token0.balance");
        assert_eq!(
            table[0].1.display(AmountFormat::Token).as_deref(),
            Some("12.5")
        );
        assert_eq!(
            table[0].1.display(AmountFormat::Auto).as_deref(),
            Some("12.5e6")
        );
        assert_eq!(table[1].0, "token0.symbol");
        assert_eq!(table[1].1.display(AmountFormat::Auto), None);
        assert_eq!(
            table[2].1.display(AmountFormat::Token),
            Some(U256::MAX.to_string())
        );
    }

    #[test]
    fn unknown_decimals_keep_the_raw_amount_distinct_from_missing() {
        let amount = Value::amount(U256::ZERO, None);
        assert_eq!(amount.json(), "0");
        assert_eq!(amount.display(AmountFormat::Token), None);
        assert_eq!(amount.display(AmountFormat::Raw).as_deref(), Some("0"));
        assert_eq!(Value::Missing.json(), Json::Null);
    }
}
