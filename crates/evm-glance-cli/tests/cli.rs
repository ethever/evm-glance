//! Exercise the CLI through pipes and a pseudo-terminal, without a public RPC endpoint.
use std::{
    io::Write,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use alloy::{
    primitives::{Address, U256, address, hex},
    sol,
    sol_types::SolCall,
};
use serde_json::{Value, json};
mod common;
use common::Server;

const HEAD: &str = "0x2a";
const WETH: Address = address!("c02aaa39b223fe8d0a0e5c4f27ead9083c756cc2");
const ONE: Address = address!("0000000000000000000000000000000000000001");
const OWNER: Address = address!("1111111111111111111111111111111111111111");
const SPENDER: Address = address!("2222222222222222222222222222222222222222");
const ADMIN: Address = address!("3333333333333333333333333333333333333333");

// Keep these wire expectations independent of the library's contract bindings.
sol! {
    function name() returns (string);
    function symbol() returns (string);
    function decimals() returns (uint8);
    function totalSupply() returns (uint256);
    function owner() returns (address);
    function paused() returns (bool);
    function cap() returns (uint256);
    function version() returns (string);
    function supportsInterface(bytes4) returns (bool);
    function balanceOf(address) returns (uint256);
    function allowance(address owner, address spender) returns (uint256);
    function ownerOf(uint256) returns (address);
    interface ERC1155 {
        function balanceOf(address owner, uint256 id) external view returns (uint256);
    }
}

#[derive(Debug)]
struct Call {
    method: &'static str,
    to: Address,
    input: String,
    response: Value,
}

fn call<C: SolCall>(to: Address, method: C, result: C::Return) -> Call {
    Call {
        method: "eth_call",
        to,
        input: hex::encode_prefixed(method.abi_encode()),
        response: json!({"result": hex::encode_prefixed(C::abi_encode_returns(&result))}),
    }
}

fn revert(to: Address, method: impl SolCall) -> Call {
    Call {
        method: "eth_call",
        to,
        input: hex::encode_prefixed(method.abi_encode()),
        response: json!({"error": {"code": 3, "message": "execution reverted"}}),
    }
}

fn storage(to: Address, slot: &str, address: Address) -> Call {
    Call {
        method: "eth_getStorageAt",
        to,
        input: slot.into(),
        // A proxy address is right-aligned in a 32-byte storage word.
        response: json!({"result": hex::encode_prefixed(address.into_word())}),
    }
}

fn evg(args: &[&str], stdin: &str, block: &str, calls: Vec<Call>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_evg"));
    cmd.arg("--no-cache").args(args);
    run(&mut cmd, stdin, block, calls)
}

fn run(cmd: &mut Command, stdin: &str, block: &str, mut calls: Vec<Call>) -> Output {
    let server = Server::new();
    let mut child = cmd
        .env("XDG_CONFIG_HOME", env!("CARGO_MANIFEST_DIR"))
        .env("ETH_RPC_URL", format!("http://{}", server.addr))
        .env_remove("EVG_CONFIG")
        .env_remove("EVG_CHAIN")
        .env_remove("EVG_STRATEGY")
        .env_remove("EVG_RPC_URLS")
        .env_remove("EVG_COLOR")
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("evg timed out: {:?}", child.wait_with_output().unwrap());
        }
        let Some(req) = server.recv() else {
            continue;
        };
        assert_eq!(req.uri.path(), "/");
        let rpc = &req.rpc;
        let params = &rpc["params"];
        let body = match rpc["method"].as_str().unwrap() {
            "eth_chainId" => json!({"result":"0x1"}),
            "eth_blockNumber" => {
                assert_eq!(block, HEAD, "explicit block must skip head lookup");
                json!({"result": HEAD})
            }
            "eth_getCode" => {
                assert_eq!(params[1], block);
                json!({"result":"0x6000"})
            }
            method @ ("eth_call" | "eth_getStorageAt") => {
                let (to, input, height) = if method == "eth_call" {
                    let tx = &params[0];
                    let data = tx.get("input").or_else(|| tx.get("data")).unwrap();
                    (&tx["to"], data, &params[1])
                } else {
                    (&params[0], &params[1], &params[2])
                };
                assert_eq!(height, block);
                let to: Address = to.as_str().unwrap().parse().unwrap();
                // Parallel metadata calls can arrive in any order. Consume each once.
                let i = calls
                    .iter()
                    .position(|c| c.method == method && c.to == to && input == &c.input)
                    .unwrap_or_else(|| panic!("unexpected call: {rpc}"));
                calls.swap_remove(i).response
            }
            _ => panic!("unexpected RPC request: {rpc}"),
        };
        req.respond(body);
    }
    let out = child.wait_with_output().unwrap();
    assert!(calls.is_empty(), "missing calls {calls:?}, output {out:?}");
    out
}

fn stdout(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn pretty_weth(query: &[&str], calls: Vec<Call>) -> String {
    let mut args = vec!["weth", "--pretty", "--color", "never"];
    args.extend(query);
    stdout(evg(&args, "", HEAD, calls))
}

// Match both cells on the same row, independent of column padding.
fn assert_row(table: &str, key: &str, value: &str) {
    assert!(
        table
            .lines()
            .any(|line| line.split('│').map(str::trim).eq(["", key, value, ""])),
        "expected {key} = {value} in {table}"
    );
}

fn json_line(out: Output, token: Address) -> Value {
    let text = stdout(out);
    assert!(!text.contains('\x1b'));
    assert_eq!(text.lines().count(), 1);
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["address"].as_str().unwrap().parse::<Address>().unwrap(),
        token
    );
    assert_eq!(doc["chain_id"], 1);
    doc
}

fn weth_metadata(supply: U256) -> Vec<Call> {
    let erc165 = supportsInterfaceCall(supportsInterfaceCall::SELECTOR.into());
    vec![
        call(WETH, nameCall, "Wrapped Ether".into()),
        call(WETH, symbolCall, "WETH".into()),
        call(WETH, decimalsCall, 18),
        call(WETH, totalSupplyCall, supply),
        call(WETH, erc165, false),
    ]
}

#[test]
fn piped_info_is_one_json_record_at_a_single_block() {
    let doc = json_line(evg(&["weth"], "", HEAD, weth_metadata(U256::MAX)), WETH);
    assert_eq!(doc.as_object().unwrap().len(), 8, "unexpected keys: {doc}");
    assert_eq!(doc["block"], 42);
    assert_eq!(doc["name"], "Wrapped Ether");
    assert_eq!(doc["symbol"], "WETH");
    assert_eq!(doc["protocol"], "erc20");
    assert_eq!(doc["decimals"], 18);
    assert_eq!(doc["total_supply"], U256::MAX.to_string());
    let args = ["--color", "always", "--unit", "e18", "weth"];
    let forced = evg(&args, "", HEAD, weth_metadata(U256::MAX));
    assert_eq!(json_line(forced, WETH), doc);
}

fn weth_extended(supply: U256, cap: U256) -> Vec<Call> {
    let mut calls = weth_metadata(supply);
    calls.extend([
        call(WETH, balanceOfCall(WETH), U256::from(1_234_567)),
        call(WETH, ownerCall, OWNER),
        call(WETH, pausedCall, false),
        call(WETH, capCall, cap),
        call(WETH, versionCall, "1.2".into()),
        // ERC-1967 implementation and admin slots.
        storage(
            WETH,
            "0x360894a13ba1a3210667c828492db98dca3e2076cc3735a920a3ca505d382bbc",
            SPENDER,
        ),
        storage(
            WETH,
            "0xb53127684a568b3173ae13b9f8a6016e243e63b6e8ee1178d6a717850b5d6103",
            ADMIN,
        ),
    ]);
    calls
}

#[test]
fn pretty_overview_includes_extra_reads_unless_basic_is_requested() {
    let supply = U256::from(100_000_000_000_000_000_000_u128);
    let pretty = pretty_weth(&[], weth_extended(supply, U256::ZERO));
    assert_row(&pretty, "name", "Wrapped Ether");
    assert_row(&pretty, "symbol", "WETH");
    assert_row(&pretty, "chain", "ethereum (1)");
    assert_row(&pretty, "block", "42");
    assert_row(&pretty, "codeSize", "2 bytes");
    assert_row(&pretty, "decimals", "18");
    assert_row(&pretty, "totalSupply", "100e18");
    assert_row(&pretty, "balanceOf(self)", "0.000000000001234567e18");
    assert_row(&pretty, "paused", "false");
    assert_row(&pretty, "cap", "0e18");
    assert!(pretty.contains(&OWNER.to_string()), "{pretty}");
    assert!(pretty.contains(&SPENDER.to_string()), "{pretty}");
    let args = ["weth", "-p", "--basic", "--unit", "e*"];
    let basic = stdout(evg(&args, "", HEAD, weth_metadata(supply)));
    assert_row(&basic, "name", "Wrapped Ether");
    assert_row(&basic, "totalSupply", "1e20");
    assert!(!basic.contains("balanceOf(self)"));
    assert!(!basic.contains(&OWNER.to_string()));
}

#[test]
fn table_uses_the_same_exponent_for_every_amount_including_account_fields() {
    let mut calls = weth_extended(U256::from(10_000), U256::from(15_000));
    calls.extend([
        call(WETH, balanceOfCall(Address::ZERO), U256::from(12)),
        call(
            WETH,
            allowanceCall {
                owner: Address::ZERO,
                spender: ONE,
            },
            U256::from(300),
        ),
    ]);
    let args = [
        "weth",
        "--output",
        "table",
        "--unit",
        "e3",
        "--account",
        "0",
        "--spender",
        "1",
    ];
    let text = stdout(evg(&args, "", HEAD, calls));
    assert_row(&text, "totalSupply", "10e3");
    assert_row(&text, "balanceOf(account)", "0.012e3");
    assert_row(&text, "allowance(account,spender)", "0.3e3");
    assert_row(&text, "balanceOf(self)", "1234.567e3");
    assert_row(&text, "cap", "15e3");
    assert_row(&text, "version", "1.2");
}

#[test]
fn extended_json_includes_the_snapshot_fields_without_terminal_formatting() {
    let args = [
        "weth",
        "--extended",
        "--output",
        "json",
        "--unit",
        "e20",
        "--color",
        "always",
        "-b",
        "17",
    ];
    let doc = json_line(
        evg(&args, "", "0x11", weth_extended(U256::MAX, U256::MAX)),
        WETH,
    );
    assert_eq!(doc["block"], 17);
    assert_eq!(doc["protocol"], "erc20");
    assert_eq!(doc["code_size"], 2);
    assert_eq!(doc["self_balance"], "1234567");
    assert_eq!(doc["owner"], OWNER.to_string());
    assert_eq!(doc["paused"], false);
    assert_eq!(doc["cap"], U256::MAX.to_string());
    assert_eq!(doc["version"], "1.2");
    assert_eq!(doc["implementation"], SPENDER.to_string());
    assert_eq!(doc["admin"], ADMIN.to_string());
    assert_eq!(doc["proxy_style"], "erc1967");
    assert_eq!(doc["incomplete"], false);
}

#[test]
fn basic_overview_includes_the_requested_balance_and_allowance() {
    let mut calls = weth_metadata(U256::MAX);
    calls.extend([
        call(WETH, balanceOfCall(Address::ZERO), U256::ZERO),
        call(
            WETH,
            allowanceCall {
                owner: Address::ZERO,
                spender: ONE,
            },
            U256::MAX,
        ),
    ]);
    let args = [
        "weth",
        "--basic",
        "--account",
        "az",
        "--spender",
        "0x1",
        "--json",
    ];
    let doc = json_line(evg(&args, "", HEAD, calls), WETH);
    assert_eq!(doc["symbol"], "WETH");
    assert!(doc.get("self_balance").is_none());
    assert_eq!(
        doc["account"],
        json!({
            "address": Address::ZERO.to_string(), "balance": "0",
            "spender": ONE.to_string(), "allowance": U256::MAX.to_string(),
        })
    );
}

#[test]
fn invalid_options_and_incompatible_queries_report_usage_errors() {
    let owner = OWNER.to_string();
    for args in [
        &["weth", "--spender", &owner][..],
        &["weth", "symbol", "--account", &owner],
        &["weth", "--basic", "--extended"],
        &["weth", "-o", "value"],
        &["weth", "supply", "--unit", "e256"],
        &["weth", "supply", "--unit", "e18", "--raw"],
        &["weth", "supply", "--output", "json", "-p"],
    ] {
        let out = evg(args, "", HEAD, vec![]);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn erc1155_can_be_identified_even_when_optional_metadata_reverts() {
    let token = SPENDER;
    let supports = |id: [u8; 4], yes| call(token, supportsInterfaceCall(id.into()), yes);
    let calls = vec![
        revert(token, nameCall),
        revert(token, symbolCall),
        revert(token, decimalsCall),
        revert(token, totalSupplyCall),
        supports(supportsInterfaceCall::SELECTOR, true),
        supports([0xff; 4], false),
        supports(hex!("80ac58cd"), false), // ERC-721
        supports(hex!("d9b67a26"), true),  // ERC-1155
    ];
    let doc = json_line(evg(&[&token.to_string()], "", HEAD, calls), token);
    assert_eq!(doc["protocol"], "erc1155");
    for key in ["name", "symbol", "decimals", "total_supply"] {
        assert_eq!(doc.get(key), Some(&Value::Null), "{key}");
    }
}

#[test]
fn piped_balance_keeps_all_digits_and_json_canonicalizes_alias() {
    let owner = OWNER.to_string();
    let balance = || vec![call(WETH, balanceOfCall(OWNER), U256::MAX)];
    let out = evg(&["weth", "balanceOf", &owner], "", HEAD, balance());
    assert_eq!(stdout(out), format!("{}\n", U256::MAX));

    let args = ["weth", &owner, "-o", "value", "--unit", "e*"];
    let out = evg(&args, "", HEAD, balance());
    assert_eq!(
        stdout(out),
        "1.15792089237316195423570985008687907853269984665640564039457584007913129639935e77\n"
    );

    // A JSON consumer always gets the raw decimal string. Even a token
    // preference cannot require an additional decimals() call here.
    let args = [
        "-j", "--unit", "token", "-b", "17", "weth", "balance", &owner,
    ];
    let doc = json_line(evg(&args, "", "0x11", balance()), WETH);
    assert_eq!(doc["block"], 17);
    assert_eq!(doc["field"], "balanceOf");
    assert_eq!(doc["value"], U256::MAX.to_string());
}

#[test]
fn value_uses_the_reported_decimals_and_falls_back_only_when_unavailable() {
    let args = ["weth", "supply", "-b", "17", "-o", "value"];
    // Pin both reads to the same historical block. Zero is a valid precision.
    for (precision, expected) in [
        (call(WETH, decimalsCall, 6), "12.345678e6\n"),
        (call(WETH, decimalsCall, 0), "12345678e0\n"),
        (revert(WETH, decimalsCall), "1.2345678e7\n"),
    ] {
        let calls = vec![
            call(WETH, totalSupplyCall, U256::from(12_345_678)),
            precision,
        ];
        assert_eq!(stdout(evg(&args, "", "0x11", calls)), expected);
    }
}

#[test]
fn explicit_units_format_piped_amounts_without_rounding_or_grouping() {
    let amount = U256::from(12_345_678_901_234_567_890_u64);
    for (unit, expected) in [
        ("e*", "1.234567890123456789e19"),
        ("default", "12345678901234.56789e6"),
        ("e18", "12.34567890123456789e18"),
        ("e20", "0.1234567890123456789e20"),
        ("e0", "12345678901234567890e0"),
        ("raw", "12345678901234567890"),
        ("token", "12345678901234.56789"),
    ] {
        let args = ["weth", "supply", "--output", "auto", "--unit", unit];
        let mut calls = vec![call(WETH, totalSupplyCall, amount)];
        if matches!(unit, "default" | "token") {
            calls.push(call(WETH, decimalsCall, 6));
        }
        assert_eq!(
            stdout(evg(&args, "", HEAD, calls)),
            format!("{expected}\n"),
            "{unit}"
        );
    }
}

#[test]
fn numeric_metadata_is_never_reinterpreted_as_an_amount() {
    let text = pretty_weth(&["symbol"], vec![call(WETH, symbolCall, "0012300".into())]);
    assert_eq!(text.lines().next(), Some("weth.symbol = 0012300"));
    let text = pretty_weth(&["decimals"], vec![call(WETH, decimalsCall, 18)]);
    assert_eq!(text.lines().next(), Some("weth.decimals = 18"));
}

#[test]
fn pretty_balance_expands_addresses_and_preserves_all_fractional_digits() {
    let zero = Address::ZERO.to_string();
    let amount = U256::from(1_088_924_170_800_877_388_827_u128);
    for (query, owner) in [
        (&["balanceOf", zero.as_str()][..], Address::ZERO),
        // A bare 40-digit address is hex, even when all its digits are numeric.
        (&["1111111111111111111111111111111111111111"], OWNER),
        (&["balance", "zero"], Address::ZERO),
        (&["bal", "az"], Address::ZERO),
        (&["0"], Address::ZERO),
        (&["0x1"], ONE),
        (&["1"], ONE),
    ] {
        let calls = vec![
            call(WETH, balanceOfCall(owner), amount),
            call(WETH, decimalsCall, 18),
        ];
        let text = pretty_weth(query, calls);
        let line = format!("weth.balanceOf {owner} = 1088.924170800877388827e18");
        assert_eq!(text.lines().next(), Some(line.as_str()), "{query:?}");
    }

    let calls = vec![call(WETH, balanceOfCall(ONE), amount)];
    assert_eq!(
        stdout(evg(&["weth", "bal", "1"], "", HEAD, calls)),
        format!("{amount}\n")
    );
}

#[test]
fn erc1155_balance_uses_the_two_argument_selector_and_full_width_id() {
    let args = [
        &SPENDER.to_string(),
        "balanceOf",
        &OWNER.to_string(),
        &U256::MAX.to_string(),
    ];
    let method = || ERC1155::balanceOfCall {
        owner: OWNER,
        id: U256::MAX,
    };
    let calls = vec![call(SPENDER, method(), U256::ZERO)];
    assert_eq!(stdout(evg(&args, "", HEAD, calls)), "0\n");

    // The ID is an identifier, while the returned balance is an item count.
    let counts = || vec![call(SPENDER, method(), U256::from(12_300))];
    let table = [&args[..], &["-o", "table"]].concat();
    let text = stdout(evg(&table, "", HEAD, counts()));
    let line = format!("{SPENDER}.balanceOf {OWNER} {} = 1.23e4", U256::MAX);
    assert_eq!(text.lines().next(), Some(line.as_str()));
    let tokens = [&args[..], &["--unit", "token"]].concat();
    assert_eq!(stdout(evg(&tokens, "", HEAD, counts())), "12300\n");
}

#[test]
fn allowance_encodes_owner_before_spender() {
    let args = [
        "weth",
        "allowance",
        &OWNER.to_string(),
        &SPENDER.to_string(),
    ];
    let method = allowanceCall {
        owner: OWNER,
        spender: SPENDER,
    };
    let calls = vec![call(WETH, method, U256::from(123))];
    assert_eq!(stdout(evg(&args, "", HEAD, calls)), "123\n");

    let method = allowanceCall {
        owner: ONE,
        spender: Address::ZERO,
    };
    let calls = vec![
        call(WETH, method, U256::from(123)),
        call(WETH, decimalsCall, 6),
    ];
    let text = pretty_weth(&["allowance", "1", "zero"], calls);
    let line = format!("weth.allowance {ONE} {} = 0.000123e6", Address::ZERO);
    assert_eq!(text.lines().next(), Some(line.as_str()));
}

#[test]
fn raw_owner_of_returns_just_the_address() {
    let args = ["--raw", &SPENDER.to_string(), "ownerOf", "7"];
    let calls = vec![call(SPENDER, ownerOfCall(U256::from(7)), OWNER)];
    assert_eq!(stdout(evg(&args, "", HEAD, calls)), format!("{OWNER}\n"));
}

#[test]
fn stdin_tokens_produce_one_scalar_per_line_in_input_order() {
    let calls = vec![
        call(WETH, symbolCall, "WETH".into()),
        call(SPENDER, symbolCall, "OTHER".into()),
    ];
    let stdin = format!("{WETH}\n{SPENDER}\n");
    assert_eq!(
        stdout(evg(&["-", "symbol"], &stdin, HEAD, calls)),
        "WETH\nOTHER\n"
    );
}

#[test]
fn failures_keep_stdout_clean_and_distinguish_usage_from_runtime() {
    let mismatch = evg(&["--chain", "137", &WETH.to_string()], "", HEAD, vec![]);
    let usage = evg(&["--invalid-option"], "", HEAD, vec![]);
    for (out, code) in [(mismatch, 1), (usage, 2)] {
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn owner_shorthand_formats_exact_units_and_does_not_invent_precision() {
    let args = ["weth", &OWNER.to_string(), "--units"];
    let amount = || call(WETH, balanceOfCall(OWNER), U256::from(1));
    let ok = vec![amount(), call(WETH, decimalsCall, 18)];
    assert_eq!(stdout(evg(&args, "", HEAD, ok)), "0.000000000000000001\n");
    for args in [&args[..], &["weth", &OWNER.to_string(), "--unit", "token"]] {
        let bad = evg(args, "", HEAD, vec![amount(), revert(WETH, decimalsCall)]);
        assert_eq!(bad.status.code(), Some(1));
        assert!(bad.stdout.is_empty());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("decimals"));
    }
}

#[test]
fn token_overview_marks_unavailable_precision_without_guessing_the_scale() {
    // An older ERC-20 may implement the required calls but omit decimals().
    let token = SPENDER;
    let calls = vec![
        call(token, nameCall, "Legacy".into()),
        call(token, symbolCall, "OLD".into()),
        revert(token, decimalsCall),
        call(token, totalSupplyCall, U256::from(123_456)),
        call(
            token,
            supportsInterfaceCall(supportsInterfaceCall::SELECTOR.into()),
            false,
        ),
        call(token, balanceOfCall(token), U256::ZERO),
        call(
            token,
            allowanceCall {
                owner: token,
                spender: token,
            },
            U256::ZERO,
        ),
    ];
    let args = [
        &token.to_string(),
        "--basic",
        "-o",
        "table",
        "--unit",
        "token",
    ];
    let text = stdout(evg(&args, "", HEAD, calls));
    assert_row(&text, "protocol", "ERC-20");
    assert_row(&text, "decimals", "—");
    assert_row(&text, "totalSupply", "—");
}

#[test]
fn owner_stream_continues_after_invalid_input_and_marks_the_error_line() {
    let calls = vec![
        call(WETH, balanceOfCall(OWNER), U256::from(1)),
        call(WETH, balanceOfCall(SPENDER), U256::from(2)),
    ];
    let input = format!("{OWNER}\ninvalid\n\n{SPENDER}\n");
    let out = evg(&["weth", "balance", "-"], &input, HEAD, calls);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"1\n2\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("line 2"));
}

#[test]
fn nft_metadata_uses_erc165_even_when_a_collection_reports_supply() {
    let token = SPENDER;
    let supports = |id: [u8; 4], yes| call(token, supportsInterfaceCall(id.into()), yes);
    let calls = || {
        vec![
            call(token, nameCall, "Collection".into()),
            call(token, symbolCall, "ART".into()),
            revert(token, decimalsCall),
            call(token, totalSupplyCall, U256::from(200)),
            supports(supportsInterfaceCall::SELECTOR, true),
            supports([0xff; 4], false),
            supports(hex!("80ac58cd"), true),
            supports(hex!("d9b67a26"), false),
        ]
    };
    let text = stdout(evg(&[&token.to_string(), "--pretty"], "", HEAD, calls()));
    assert_row(&text, "protocol", "ERC-721");
    assert_row(&text, "name", "Collection");
    assert_row(&text, "symbol", "ART");
    assert_row(&text, "totalSupply", "2e2");
    for key in ["decimals", "balanceOf(self)", "paused", "cap", "owner"] {
        assert_row(&text, key, "—");
    }
    // In addition to both outer borders the overview separates groups of fields.
    let rules = text
        .lines()
        .filter(|line| line.contains("──") || line.contains("══"))
        .count();
    assert!(rules >= 3, "{text}");
    assert!(!text.contains('\x1b'));

    let args = [&token.to_string(), "-o", "table", "--unit", "token"];
    let counts = stdout(evg(&args, "", HEAD, calls()));
    assert_row(&counts, "totalSupply", "200");
    assert_row(&counts, "decimals", "—");
}

#[test]
fn only_tables_accept_color_and_even_token_amounts_are_copyable() {
    let supply = || call(WETH, totalSupplyCall, U256::from(1_234_567_891_234_u64));
    let scaled = || vec![supply(), call(WETH, decimalsCall, 6)];
    for mode in ["auto", "never", "always"] {
        let args = [
            "weth", "supply", "-o", "table", "--unit", "token", "--color", mode,
        ];
        let text = stdout(evg(&args, "", HEAD, scaled()));
        assert!(text.contains('│'), "{text}");
        assert!(text.contains("1234567.891234"), "{text}");
        assert_eq!(text.contains("\x1b["), mode == "always", "{text:?}");
        if mode != "always" {
            assert_eq!(
                text.lines().next(),
                Some("weth.totalSupply = 1234567.891234")
            );
        }
    }

    for flag in [None, Some("--raw")] {
        let mut args = vec!["weth", "supply", "--color", "always"];
        args.extend(flag);
        assert_eq!(
            stdout(evg(&args, "", HEAD, vec![supply()])),
            "1234567891234\n"
        );
    }
    let units = ["weth", "supply", "-u", "--color", "always"];
    assert_eq!(stdout(evg(&units, "", HEAD, scaled())), "1234567.891234\n");
}

#[cfg(target_os = "linux")]
#[test]
fn terminal_defaults_to_the_token_exponent_and_respects_color_overrides() {
    // Only util-linux script supports these options. Other platforms still run
    // the pipe tests above, which need no external utility.
    if !Command::new("script")
        .arg("--version")
        .output()
        .is_ok_and(|v| {
            v.status.success() && String::from_utf8_lossy(&v.stdout).contains("util-linux")
        })
    {
        return;
    }
    // With neither --output nor --unit, the terminal should use the token's
    // exponent even when normalizing the amount would produce another one.
    let mut pty = Command::new("script");
    pty.args([
        "-qec",
        r#"exec "$EVG" --no-config --no-cache --color never weth supply"#,
        "/dev/null",
    ])
    .env_clear()
    .env("SHELL", "/bin/sh")
    .env("EVG", env!("CARGO_BIN_EXE_evg"));
    let calls = vec![
        call(
            WETH,
            totalSupplyCall,
            U256::from(12_345_000_000_000_000_000_u64),
        ),
        call(WETH, decimalsCall, 18),
    ];
    let text = stdout(run(&mut pty, "", HEAD, calls));
    assert_eq!(text.lines().next(), Some("weth.totalSupply = 12.345e18"));
    assert_row(&text, "block", "42");

    for (mode, term, no_color, expected) in [
        ("auto", "xterm-256color", false, true),
        ("auto", "xterm-256color", true, false),
        ("auto", "dumb", false, false),
        ("never", "xterm-256color", false, false),
        ("always", "xterm-256color", true, true),
    ] {
        // Pass paths through the environment so spaces in the build path are harmless.
        let mut pty = Command::new("script");
        pty.args([
            "-qec",
            r#"exec "$EVG" --no-config --no-cache --chain 1 --color "$MODE" weth address"#,
            "/dev/null",
        ])
        .env_clear()
        .env("SHELL", "/bin/sh")
        .env("TERM", term)
        .env("EVG", env!("CARGO_BIN_EXE_evg"))
        .env("MODE", mode);
        if no_color {
            pty.env("NO_COLOR", "1");
        }
        let text = stdout(pty.output().unwrap());
        assert!(text.contains(&WETH.to_string()), "{text:?}");
        if !expected {
            assert!(
                text.starts_with(&format!("weth.address = {WETH}")),
                "{text:?}"
            );
        }
        assert_eq!(
            text.contains("\x1b["),
            expected,
            "{mode} {term} NO_COLOR={no_color}: {text:?}"
        );
    }
}
