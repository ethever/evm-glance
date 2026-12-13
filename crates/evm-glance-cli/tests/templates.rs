//! Explicit protocol templates, exercised through the binary and a local node.
use std::{
    collections::BTreeSet,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use alloy::{
    primitives::{
        Address, B256, U256, address,
        aliases::{I24, I56, U24, U112, U160},
        hex,
    },
    sol,
    sol_types::SolCall,
};
use serde_json::{Value, json};
use tempfile::TempDir;
mod common;
use common::Server;

const TARGET: &str = "0x1111111111111111111111111111111111111111";
const POOL: Address = Address::repeat_byte(0x11);
const FACTORY: Address = Address::repeat_byte(0x22);
const USDC: Address = address!("a0b86991c6218b36c1d19d4a2e9eb0ce3606eb48");
const WETH: Address = address!("c02aaa39b223fe8d0a0e5c4f27ead9083c756cc2");
const V2: &str = "uniswap-v2";
const V3: &str = "uniswap-v3";

// Define the wire format independently of evm-glance's own bindings. Match
// full calldata, including the sign extension of narrow negative integers.
sol! {
    function name() returns (string);
    function symbol() returns (string);
    function decimals() returns (uint8);
    function totalSupply() returns (uint256);
    function balanceOf(address) returns (uint256);
    function ownerOf(uint256) returns (address);
    interface MultiToken {
        function balanceOf(address owner, uint256 id) external view returns (uint256);
    }

    function factory() returns (address);
    function token0() returns (address);
    function token1() returns (address);
    function getReserves() returns (uint112 r0, uint112 r1, uint32 timestamp);
    function price0CumulativeLast() returns (uint256);
    function price1CumulativeLast() returns (uint256);
    function kLast() returns (uint256);

    function fee() returns (uint24);
    function tickSpacing() returns (int24);
    function maxLiquidityPerTick() returns (uint128);
    function slot0() returns (
        uint160 price, int24 tick, uint16 index, uint16 cardinality,
        uint16 next, uint8 protocol, bool unlocked
    );
    function liquidity() returns (uint128);
    function feeGrowthGlobal0X128() returns (uint256);
    function feeGrowthGlobal1X128() returns (uint256);
    function protocolFees() returns (uint128 fee0, uint128 fee1);
    function ticks(int24) returns (
        uint128 gross, int128 net, uint256 growth0, uint256 growth1,
        int56 cumulative, uint160 perLiquidity, uint32 secondsOutside, bool initialized
    );
    function tickBitmap(int16) returns (uint256);
    function positions(bytes32) returns (
        uint128 amount, uint256 growth0, uint256 growth1, uint128 owed0, uint128 owed1
    );
}

#[derive(Debug)]
struct Call {
    node: &'static str,
    to: Address,
    data: String,
    reply: Value,
}

fn call<C: SolCall>(to: Address, method: C, result: C::Return) -> Call {
    Call {
        node: "/",
        to,
        data: hex::encode_prefixed(method.abi_encode()),
        reply: json!({"result": hex::encode_prefixed(C::abi_encode_returns(&result))}),
    }
}

struct Fixture {
    home: TempDir,
    server: Server,
}

impl Fixture {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            server: Server::new(),
        }
    }

    // Persist only the private cache between invocations. An empty call list
    // forbids *any* RPC, including a fresh chain or head lookup on a cache hit.
    fn run(&self, args: &[&str], mut calls: Vec<Call>, status: i32) -> String {
        let mut chains: BTreeSet<_> = calls.iter().map(|call| call.node).collect();
        let addr = self.server.addr;
        let mut nodes = format!("http://{addr}/");
        if chains.contains("/backup") {
            nodes.push_str(&format!(",http://{addr}/backup"));
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_evg"))
            .env_clear()
            .env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path())
            .env("XDG_CACHE_HOME", self.home.path().join("cache"))
            .env("EVG_RPC_URLS", nodes)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let pinned = args
            .windows(2)
            .find(|pair| matches!(pair[0], "-b" | "--block"));
        let height = pinned.map_or(42, |pair| pair[1].parse::<u64>().unwrap());
        let block = format!("0x{height:x}");
        let mut head = !calls.is_empty() && pinned.is_none();
        let deadline = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!(
                    "{args:?} timed out: {:?}",
                    child.wait_with_output().unwrap()
                );
            }
            let Some(req) = self.server.recv() else {
                continue;
            };
            let node = req.uri.path();
            let rpc = &req.rpc;
            let params = &rpc["params"];
            let reply = match rpc["method"].as_str().unwrap() {
                "eth_chainId" if chains.remove(node) => json!({"result": "0x1"}),
                "eth_blockNumber" if head && node == "/" => {
                    head = false;
                    json!({"result": block})
                }
                "eth_getCode" if !calls.is_empty() => {
                    assert_eq!(params[0], TARGET);
                    assert_eq!(params[1], block);
                    json!({"result": "0x6000"})
                }
                "eth_call" => {
                    assert_eq!(params[1], block);
                    let tx = &params[0];
                    let to: Address = tx["to"].as_str().unwrap().parse().unwrap();
                    let data = tx.get("input").or_else(|| tx.get("data")).unwrap();
                    // Calls within one snapshot may arrive in any order.
                    let index = calls
                        .iter()
                        .position(|c| c.node == node && c.to == to && data == &c.data)
                        .unwrap_or_else(|| panic!("{args:?} unexpected call to {node}: {rpc}"));
                    calls.swap_remove(index).reply
                }
                _ => panic!("{args:?} unexpected RPC: {rpc}"),
            };
            req.respond(reply);
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{args:?}: {out:?}");
        assert!(
            chains.is_empty() && !head,
            "missing snapshot lookup for {args:?}"
        );
        if status != 0 {
            // An error can cancel sibling calls in a concurrent overview.
            assert!(
                calls.iter().all(|c| c.reply.get("result").is_some()),
                "unreached failure: {calls:?}"
            );
            assert!(out.stdout.is_empty() && !out.stderr.is_empty(), "{out:?}");
            return String::from_utf8(out.stderr).unwrap();
        }
        assert!(calls.is_empty(), "{args:?} missing {calls:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str], calls: Vec<Call>) -> Value {
        let text = self.run(args, calls, 0);
        assert_eq!(text.lines().count(), 1);
        serde_json::from_str(&text).unwrap()
    }
}

#[test]
fn list_and_invalid_template_queries_are_offline() {
    let f = Fixture::new();
    let list = f.run(&["templates"], vec![], 0);
    for template in ["erc20", "erc721", "erc1155", V2, V3] {
        assert!(list.contains(template), "{list}");
        f.run(&[template], vec![], 2);
    }
    let detail = f.json(&["templates", "v3", "-j"], vec![]);
    assert_eq!(detail["template"], V3);
    let ticks = detail["getters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "ticks")
        .unwrap();
    assert_eq!(ticks["arguments"], "TICK");
    assert_eq!(ticks["returns"], "tuple");
    assert!(ticks["example"].as_str().unwrap().contains("ticks -60"));
    for args in [
        &["templates", "unknown"][..],
        &["templates", "-o", "value"],
        &["templates", "--units"],
        // The management command is reserved only in the first position.
        &["erc20", "cache", "--chain", "1"],
        &["erc20", TARGET, "ownerOf", "1"],
        &["erc721", TARGET, "allowance", "1", "2"],
        &["erc721", TARGET, "--account", "1", "--spender", "2"],
        &["erc1155", TARGET, "balanceOf", "0"],
        &["erc1155", TARGET, "--account", "1"],
        &[V2, TARGET, "slot0"],
        &[V3, TARGET, "getReserves"],
        &[V2, TARGET, "--account", "0"],
        &[V2, TARGET, "getReserves", "-o", "value"],
        &[V3, TARGET, "slot0", "-o", "value"],
        &[V3, TARGET, "ticks"],
        &[V3, TARGET, "ticks", "-8388609"],
        &[V3, TARGET, "ticks", "8388608"],
        &[V3, TARGET, "tickBitmap", "32768"],
        &[V3, TARGET, "positions", "0x01"],
        &[V3, TARGET, "observations", "-1"],
    ] {
        f.run(args, vec![], 2);
    }
}

#[test]
fn template_help_explains_the_lp_name_and_shows_a_runnable_read_offline() {
    let f = Fixture::new();
    // Neither an invalid config nor an unreachable RPC should block discovery.
    let help = f.run(
        &["--config", "/missing/evg.toml", "templates", V2, "name"],
        vec![],
        0,
    );
    assert!(help.contains("LP token name") && help.contains("name() returns (string)"));
    assert!(help.contains("evg uniswap-v2 PAIR_ADDRESS name"));
    assert!(help.contains("evg uniswap-v2 0xB4e16d0168e52d35CaCD2c6185b44281Ec28C9Dc name -c 1"));
    let list = f.run(&["templates", V2, "-o", "table"], vec![], 0);
    assert!(list.contains("evg templates uniswap-v2 name") && list.contains("PAIR_ADDRESS"));
    assert!(
        list.lines()
            .any(|l| l.contains("LP token name") && l.contains("string"))
    );
    let plain = f.run(&["templates", V2], vec![], 0);
    assert!(plain.lines().any(|l| l == "balanceOf\tOWNER"));
    assert!(!plain.contains("evg ") && !plain.contains('\x1b'));
    let reserve = f.json(&["templates", "v2", "reserve0", "-j"], vec![]);
    assert_eq!(reserve["returns"], "uint112");
    assert!(
        reserve["signature"]
            .as_str()
            .unwrap()
            .contains("getReserves()")
    );
}

#[test]
fn reverse_lookup_keeps_per_template_meanings_and_arguments() {
    let f = Fixture::new();
    let matches = f.json(&["templates", "name", "-j"], vec![]);
    let matches = matches.as_array().unwrap();
    assert_eq!(
        matches
            .iter()
            .map(|g| g["template"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["erc20", "erc721", "erc1155", V2]
    );
    assert_eq!(matches[3]["description"], "LP token name");
    let detail = f.json(&["templates", "v2", "NAME", "-j"], vec![]);
    assert_eq!(detail, matches[3]);
    let balances = f.json(&["templates", "bal", "-j"], vec![]);
    assert_eq!(balances[0]["arguments"], "OWNER");
    assert_eq!(balances[2]["arguments"], "OWNER ID");
    let table = f.run(&["templates", "name", "-o", "table"], vec![], 0);
    assert!(table.contains("evg uniswap-v2 PAIR_ADDRESS name"));
    assert!(!table.contains("uniswap-v3"));
}

#[test]
fn confusing_help_and_reads_reports_a_correction_without_rpc() {
    let f = Fixture::new();
    let error = f.run(&[V2, "name"], vec![], 2);
    assert!(error.contains("evg uniswap-v2 PAIR_ADDRESS name"));
    assert!(error.contains("evg templates uniswap-v2 name"));
    let error = f.run(&["templates", V3, "name"], vec![], 2);
    assert!(error.contains("evg templates uniswap-v3"));
    let error = f.run(&["templates", V2, "balanceOf", "1"], vec![], 2);
    assert!(error.contains("evg TEMPLATE TARGET GETTER"));
}

#[test]
fn explicit_token_overviews_request_only_the_selected_metadata() {
    let f = Fixture::new();
    for template in ["erc20", "erc721", "erc1155"] {
        let mut calls = vec![
            call(POOL, nameCall, "Example".into()),
            call(POOL, symbolCall, "EX".into()),
        ];
        if template != "erc1155" {
            calls.push(call(POOL, totalSupplyCall, U256::MAX));
        }
        if template == "erc20" {
            calls.push(call(POOL, decimalsCall, 6));
        }
        let doc = f.json(&[template, TARGET, "--json"], calls);
        assert_eq!(doc["template"], template);
        assert_eq!(doc["protocol"], template);
        assert_eq!(doc["symbol"], "EX");
        assert_eq!(doc["decimals"].as_u64(), (template == "erc20").then_some(6));
        assert_eq!(
            doc["total_supply"],
            json!((template != "erc1155").then(|| U256::MAX.to_string()))
        );
    }
}

#[test]
fn explicit_token_getters_keep_full_width_ids_and_distinct_balance_selectors() {
    let f = Fixture::new();
    let id = U256::MAX.to_string();
    let owner = f.run(
        &["erc721", TARGET, "ownerOf", &id],
        vec![call(POOL, ownerOfCall(U256::MAX), USDC)],
        0,
    );
    assert_eq!(owner, format!("{USDC}\n"));
    let multi = MultiToken::balanceOfCall {
        owner: Address::ZERO,
        id: U256::MAX,
    };
    let count = f.run(
        &["erc1155", TARGET, "balanceOf", "az", &id],
        vec![call(POOL, multi, U256::MAX)],
        0,
    );
    assert_eq!(count, format!("{id}\n"));
    let balance = f.run(
        &["erc20", "usdc", "0", "-o", "value"],
        vec![
            call(USDC, balanceOfCall(Address::ZERO), U256::from(12_345_678)),
            call(USDC, decimalsCall, 6),
        ],
        0,
    );
    assert_eq!(balance, "12.345678e6\n");
}

#[test]
fn cache_distinguishes_templates_even_for_identical_calldata() {
    let f = Fixture::new();
    // All three queries use the same address, block, arguments and selector.
    for (template, n) in [("erc20", 5), ("erc721", 7), ("", 11)] {
        let mut args = vec![TARGET, "balanceOf", "0", "-j"];
        if !template.is_empty() {
            args.insert(0, template);
        }
        let calls = vec![call(POOL, balanceOfCall(Address::ZERO), U256::from(n))];
        let doc = f.json(&args, calls);
        assert_eq!(doc["value"], n.to_string());
        assert_eq!(
            doc["template"].as_str(),
            (!template.is_empty()).then_some(template)
        );
    }
    let hit = f.json(&["erc20", TARGET, "bal", "zero", "-j"], vec![]);
    assert_eq!(hit["cache"]["hit"], true);
    assert_eq!(hit["value"], "5");
}

// Use distinct reserves, balances and LP supply to catch accidental reuse.
// Even answers for known token addresses must come from this block's node.
fn pool_calls() -> Vec<Call> {
    vec![
        call(POOL, factoryCall, FACTORY),
        call(POOL, token0Call, USDC),
        call(POOL, token1Call, WETH),
        call(USDC, nameCall, "USD Coin".into()),
        call(USDC, symbolCall, "USDC".into()),
        call(USDC, decimalsCall, 6),
        call(USDC, balanceOfCall(POOL), U256::from(12_345_679)),
        call(WETH, nameCall, "Wrapped Ether".into()),
        call(WETH, symbolCall, "WETH".into()),
        call(WETH, decimalsCall, 18),
        call(
            WETH,
            balanceOfCall(POOL),
            U256::from(123_456_789_012_345_678_902_u128),
        ),
    ]
}

fn assert_pool(doc: &Value, template: &str) {
    assert_eq!(doc["template"], template);
    assert_eq!(doc["chain_id"], 1);
    assert_eq!(doc["address"], TARGET);
    assert_eq!(doc["block"], 42);
    assert_eq!(doc["factory"], FACTORY.to_string());
    assert_eq!(
        doc["token0"],
        json!({
            "address": USDC.to_string(), "name": "USD Coin", "symbol": "USDC",
            "decimals": 6, "balance": "12345679"
        })
    );
    assert_eq!(
        doc["token1"],
        json!({
            "address": WETH.to_string(), "name": "Wrapped Ether", "symbol": "WETH",
            "decimals": 18, "balance": "123456789012345678902"
        })
    );
}

fn assert_row(table: &str, key: &str, value: &str) {
    assert!(
        table
            .lines()
            .any(|line| line.split('│').map(str::trim).eq(["", key, value, ""])),
        "expected {key} = {value} in {table}"
    );
}

fn reserves() -> Call {
    call(
        POOL,
        getReservesCall,
        getReservesReturn {
            r0: U112::from(12_345_678),
            r1: U112::from(123_456_789_012_345_678_901_u128),
            timestamp: 4_000_000_000,
        },
    )
}

fn reserves_json() -> Value {
    json!({
        "reserve0": "12345678", "reserve1": "123456789012345678901",
        "blockTimestampLast": 4_000_000_000_u32,
    })
}

fn v2_calls() -> Vec<Call> {
    let mut calls = pool_calls();
    calls.extend([
        reserves(),
        call(POOL, price0CumulativeLastCall, U256::MAX),
        call(POOL, price1CumulativeLastCall, U256::from(789)),
        call(POOL, kLastCall, U256::ZERO),
        call(POOL, nameCall, "Uniswap V2".into()),
        call(POOL, symbolCall, "UNI-V2".into()),
        call(POOL, decimalsCall, 18),
        call(
            POOL,
            totalSupplyCall,
            U256::from(3_000_000_000_000_000_000_u64),
        ),
        call(POOL, balanceOfCall(POOL), U256::from(9)),
    ]);
    calls
}

#[test]
fn v2_overview_preserves_raw_units_and_reuses_the_snapshot_for_twelve_hours() {
    let f = Fixture::new();
    let doc = f.json(&[V2, TARGET], v2_calls());
    assert_pool(&doc, V2);
    assert_eq!(doc["name"], "Uniswap V2");
    assert_eq!(doc["symbol"], "UNI-V2");
    assert_eq!(doc["decimals"], 18);
    assert_eq!(doc["totalSupply"], "3000000000000000000");
    assert_eq!(doc["balanceOfSelf"], "9");
    assert_eq!(doc["getReserves"], reserves_json());
    assert_eq!(doc["price0CumulativeLast"], U256::MAX.to_string());
    assert_eq!(doc["price1CumulativeLast"], "789");
    assert_eq!(doc["kLast"], "0");

    // Age only this test's snapshot. Changing formats must not refresh its TTL.
    let cache = f.json(&["cache", "info", "-j"], vec![]);
    assert_eq!(cache["entries"], 1);
    assert_eq!(cache["ttl_secs"], 43_200);
    let db = rusqlite::Connection::open(cache["path"].as_str().unwrap()).unwrap();
    let age = |secs: i64| {
        let n = db
            .execute("UPDATE entries SET written = written - ?", [secs * 1000])
            .unwrap();
        assert_eq!(n, 1);
    };
    age(42_000);
    let table = f.run(&[V2, TARGET, "-o", "table"], vec![], 0);
    assert_row(&table, "getReserves.reserve0", "12.345678e6");
    assert_row(&table, "getReserves.reserve1", "123.456789012345678901e18");
    assert_row(&table, "totalSupply", "3e18");
    assert_row(&table, "token0.balanceOf(pool)", "12.345679e6");
    let hit = f.json(&[V2, TARGET, "-j"], vec![]);
    assert_eq!(hit["cache"]["hit"], true);
    assert_eq!(hit["getReserves"], reserves_json());
    age(1_200);
    assert_eq!(f.json(&[V2, TARGET], v2_calls()), doc);
}

#[test]
fn v2_reserves_are_one_call_unless_a_formatted_amount_needs_precision() {
    let f = Fixture::new();
    let doc = f.json(&[V2, TARGET, "getReserves", "-b", "17"], vec![reserves()]);
    assert_eq!(doc["block"], 17);
    assert_eq!(doc["field"], "getReserves");
    assert_eq!(doc["value"], reserves_json());
    let r0 = vec![
        reserves(),
        call(POOL, token0Call, USDC),
        call(USDC, decimalsCall, 6),
    ];
    let r1 = vec![
        reserves(),
        call(POOL, token1Call, WETH),
        call(WETH, decimalsCall, 18),
    ];
    assert_eq!(
        f.run(&[V2, TARGET, "reserve0", "-o", "value"], r0, 0),
        "12.345678e6\n"
    );
    assert_eq!(
        f.run(&[V2, TARGET, "reserve1", "-o", "value"], r1, 0),
        "123.456789012345678901e18\n"
    );
    assert_eq!(
        f.run(&[V2, TARGET, "reserve0", "--unit", "token"], vec![], 0),
        "12.345678\n"
    );
    assert_eq!(
        f.run(&[V2, TARGET, "reserve1"], vec![reserves()], 0),
        "123456789012345678901\n"
    );
}

#[test]
fn fallback_restarts_the_reserve_and_precision_reads_on_the_same_block() {
    let f = Fixture::new();
    let mut calls = vec![
        reserves(),
        call(POOL, token0Call, USDC),
        call(USDC, decimalsCall, 6),
    ];
    // The first node returns a reserve, then fails during the underlying
    // precision lookup. Only the second node's complete result is usable.
    calls[2].reply = json!({"error": {"code": -32000, "message": "backend unavailable"}});
    let backup = getReservesReturn {
        r0: U112::from(99),
        r1: U112::ZERO,
        timestamp: 8,
    };
    for mut call in [
        call(POOL, getReservesCall, backup),
        call(POOL, token0Call, USDC),
        call(USDC, decimalsCall, 6),
    ] {
        call.node = "/backup";
        calls.push(call);
    }
    let value = f.run(&[V2, TARGET, "reserve0", "-o", "value"], calls, 0);
    assert_eq!(value, "0.000099e6\n");
}

fn slot() -> Call {
    call(
        POOL,
        slot0Call,
        slot0Return {
            price: U160::MAX,
            tick: I24::try_from(-120).unwrap(),
            index: 3,
            cardinality: 5,
            next: 8,
            protocol: 17,
            unlocked: true,
        },
    )
}

fn slot_json() -> Value {
    json!({
        "sqrtPriceX96": U160::MAX.to_string(), "tick": -120,
        "observationIndex": 3, "observationCardinality": 5,
        "observationCardinalityNext": 8, "feeProtocol": 17, "unlocked": true,
    })
}

fn v3_calls() -> Vec<Call> {
    let mut calls = pool_calls();
    calls.extend([
        call(POOL, feeCall, U24::from(3_000)),
        call(POOL, tickSpacingCall, I24::try_from(60).unwrap()),
        call(POOL, maxLiquidityPerTickCall, u128::MAX),
        slot(),
        call(POOL, liquidityCall, u128::MAX - 1),
        call(POOL, feeGrowthGlobal0X128Call, U256::ZERO),
        call(POOL, feeGrowthGlobal1X128Call, U256::MAX),
        call(
            POOL,
            protocolFeesCall,
            protocolFeesReturn {
                fee0: 1_234_567,
                fee1: 2_000_000_000_000_000_001,
            },
        ),
    ]);
    calls
}

#[test]
fn v3_overview_keeps_price_liquidity_and_accumulators_exact() {
    let f = Fixture::new();
    let doc = f.json(&[V3, TARGET, "-j", "--unit", "e6"], v3_calls());
    assert_pool(&doc, V3);
    assert_eq!(doc["fee"], 3_000);
    assert_eq!(doc["tickSpacing"], 60);
    assert_eq!(doc["maxLiquidityPerTick"], u128::MAX.to_string());
    assert_eq!(doc["slot0"], slot_json());
    assert_eq!(doc["liquidity"], (u128::MAX - 1).to_string());
    assert_eq!(doc["feeGrowthGlobal0X128"], "0");
    assert_eq!(doc["feeGrowthGlobal1X128"], U256::MAX.to_string());
    assert_eq!(
        doc["protocolFees"],
        json!({"token0": "1234567", "token1": "2000000000000000001"})
    );
    let table = f.run(&[V3, TARGET, "-p"], vec![], 0);
    assert_row(&table, "slot0.sqrtPriceX96", &U160::MAX.to_string());
    assert_row(&table, "liquidity", &(u128::MAX - 1).to_string());
    assert_row(&table, "maxLiquidityPerTick", &u128::MAX.to_string());
    assert_row(&table, "protocolFees.token0", "1.234567e6");
    assert_row(&table, "protocolFees.token1", "2.000000000000000001e18");
}

#[test]
fn v3_group_and_scalar_reads_do_not_require_a_full_overview() {
    let f = Fixture::new();
    let doc = f.json(&[V3, TARGET, "slot0", "-j"], vec![slot()]);
    assert_eq!(doc["field"], "slot0");
    assert_eq!(doc["value"], slot_json());
    let calls = vec![call(POOL, liquidityCall, u128::MAX)];
    let value = f.run(
        &[V3, TARGET, "liquidity", "--unit", "e18", "-o", "value"],
        calls,
        0,
    );
    assert_eq!(value, format!("{}\n", u128::MAX));
    assert_eq!(f.run(&[V3, TARGET, "tick"], vec![slot()], 0), "-120\n");
}

#[test]
fn v3_signed_tick_and_bitmap_keys_are_sign_extended_and_cached_separately() {
    let f = Fixture::new();
    let tick = ticksCall(I24::try_from(-120).unwrap());
    let data = ticksReturn {
        gross: u128::MAX,
        net: i128::MIN,
        growth0: U256::MAX,
        growth1: U256::ZERO,
        cumulative: I56::MIN,
        perLiquidity: U160::MAX,
        secondsOutside: u32::MAX,
        initialized: true,
    };
    let doc = f.json(
        &[V3, TARGET, "ticks", "-120", "-j"],
        vec![call(POOL, tick, data)],
    );
    assert_eq!(doc["argument"], "-120");
    let value = &doc["value"];
    assert_eq!(value["liquidityGross"], u128::MAX.to_string());
    assert_eq!(value["liquidityNet"], i128::MIN.to_string());
    assert_eq!(value["feeGrowthOutside0X128"], U256::MAX.to_string());
    assert_eq!(value["tickCumulativeOutside"], I56::MIN.to_string());
    assert_eq!(
        value["secondsPerLiquidityOutsideX128"],
        U160::MAX.to_string()
    );
    assert_eq!(value["secondsOutside"], u32::MAX);
    assert_eq!(value["initialized"], true);

    for (word, result) in [(i16::MIN, U256::MAX), (i16::MAX, U256::ZERO)] {
        let args = [V3, TARGET, "tickBitmap", &word.to_string()];
        let calls = vec![call(POOL, tickBitmapCall(word), result)];
        assert_eq!(f.run(&args, calls, 0), format!("{result}\n"));
    }
    let cached = f.run(&["v3", TARGET, "tickBitmap", "-32768"], vec![], 0);
    assert_eq!(cached, format!("{}\n", U256::MAX));
}

#[test]
fn v3_position_key_keeps_all_thirty_two_bytes() {
    let f = Fixture::new();
    let key = B256::with_last_byte(7);
    let data = positionsReturn {
        amount: 1,
        growth0: U256::MAX,
        growth1: U256::ZERO,
        owed0: 2,
        owed1: u128::MAX,
    };
    let args = [V3, TARGET, "positions", &key.to_string(), "-j"];
    let doc = f.json(&args, vec![call(POOL, positionsCall(key), data)]);
    assert_eq!(doc["argument"], key.to_string());
    assert_eq!(doc["value"]["liquidity"], "1");
    assert_eq!(doc["value"]["tokensOwed1"], u128::MAX.to_string());
}

fn replace_reply(calls: &mut [Call], to: Address, getter: impl SolCall, reply: Value) {
    let data = hex::encode_prefixed(getter.abi_encode());
    calls
        .iter_mut()
        .find(|c| c.to == to && c.data == data)
        .unwrap()
        .reply = reply;
}

#[test]
fn optional_metadata_revert_is_visible_and_never_invents_eighteen_decimals() {
    let f = Fixture::new();
    let mut calls = v2_calls();
    let revert = json!({"error": {"code": 3, "message": "execution reverted"}});
    replace_reply(&mut calls, USDC, decimalsCall, revert);
    let doc = f.json(&[V2, TARGET], calls);
    assert_eq!(doc["token0"].get("decimals"), Some(&Value::Null));
    assert_eq!(doc["getReserves"], reserves_json());
    let table = f.run(&[V2, TARGET, "-p"], vec![], 0);
    assert_row(&table, "token0.decimals", "—");
    assert_row(&table, "getReserves.reserve0", "1.2345678e7");
}

#[test]
fn core_reverts_and_node_failures_on_optional_metadata_leave_no_snapshot() {
    let mut f = Fixture::new();
    let mut wrong_contract = v2_calls();
    let revert = json!({"error": {"code": 3, "message": "execution reverted"}});
    replace_reply(&mut wrong_contract, POOL, getReservesCall, revert);

    let mut missing_state = v3_calls();
    // An envelope with neither result nor error is a transport/response
    // failure. It must not be mistaken for an unsupported decimals() call.
    replace_reply(&mut missing_state, USDC, decimalsCall, json!({}));
    for (template, calls, getter) in [
        (V2, wrong_contract, "getReserves"),
        (V3, missing_state, "decimals"),
    ] {
        let err = f.run(&[template, TARGET], calls, 1);
        assert!(err.contains(getter), "{err}");
        // Concurrent siblings can still be queued when the failed read is
        // cancelled. Isolate those requests but retain the entire cache.
        f.server = Server::new();
        let cache = f.json(&["cache", "info", "-j"], vec![]);
        assert_eq!(cache["entries"], 0);
    }
}
