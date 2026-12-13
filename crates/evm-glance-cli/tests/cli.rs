//! Exercise the CLI through pipes, without a public RPC endpoint.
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
const OWNER: Address = address!("1111111111111111111111111111111111111111");
const SPENDER: Address = address!("2222222222222222222222222222222222222222");

// Keep these wire expectations independent of the library's contract bindings.
sol! {
    function name() returns (string);
    function symbol() returns (string);
    function decimals() returns (uint8);
    function totalSupply() returns (uint256);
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
    to: Address,
    input: String,
    response: Value,
}

fn call<C: SolCall>(to: Address, method: C, result: C::Return) -> Call {
    Call {
        to,
        input: hex::encode_prefixed(method.abi_encode()),
        response: json!({"result": hex::encode_prefixed(C::abi_encode_returns(&result))}),
    }
}

fn revert(to: Address, method: impl SolCall) -> Call {
    Call {
        to,
        input: hex::encode_prefixed(method.abi_encode()),
        response: json!({"error": {"code": 3, "message": "execution reverted"}}),
    }
}

fn evg(args: &[&str], stdin: &str, block: &str, mut calls: Vec<Call>) -> Output {
    let server = Server::new();
    let mut child = Command::new(env!("CARGO_BIN_EXE_evg"))
        .args(args)
        .env("XDG_CONFIG_HOME", env!("CARGO_MANIFEST_DIR"))
        .env("ETH_RPC_URL", format!("http://{}", server.addr))
        .env_remove("EVG_CONFIG")
        .env_remove("EVG_CHAIN")
        .env_remove("EVG_STRATEGY")
        .env_remove("EVG_RPC_URLS")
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
            "eth_call" => {
                assert_eq!(params[1], block);
                let tx = &params[0];
                let to: Address = tx["to"].as_str().unwrap().parse().unwrap();
                let data = tx.get("input").or_else(|| tx.get("data")).unwrap();
                // Parallel metadata calls can arrive in any order. Consume each once.
                let i = calls
                    .iter()
                    .position(|c| c.to == to && data == &c.input)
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

fn json_line(out: Output, token: Address) -> Value {
    let text = stdout(out);
    assert_eq!(text.lines().count(), 1);
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["address"].as_str().unwrap().parse::<Address>().unwrap(),
        token
    );
    assert_eq!(doc["chain_id"], 1);
    doc
}

#[test]
fn piped_info_is_one_json_record_at_a_single_block() {
    let erc165 = supportsInterfaceCall(supportsInterfaceCall::SELECTOR.into());
    let calls = vec![
        call(WETH, nameCall, "Wrapped Ether".into()),
        call(WETH, symbolCall, "WETH".into()),
        call(WETH, decimalsCall, 18),
        call(WETH, totalSupplyCall, U256::MAX),
        call(WETH, erc165, false),
    ];
    let doc = json_line(evg(&["weth"], "", HEAD, calls), WETH);
    assert_eq!(doc["block"], 42);
    assert_eq!(doc["name"], "Wrapped Ether");
    assert_eq!(doc["symbol"], "WETH");
    assert_eq!(doc["protocol"], "erc20");
    assert_eq!(doc["decimals"], 18);
    assert_eq!(doc["total_supply"], U256::MAX.to_string());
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

    let args = ["--json", "-b", "17", "weth", "balance", &owner];
    let doc = json_line(evg(&args, "", "0x11", balance()), WETH);
    assert_eq!(doc["block"], 17);
    assert_eq!(doc["field"], "balanceOf");
    assert_eq!(doc["value"], U256::MAX.to_string());
}

#[test]
fn erc1155_balance_uses_the_two_argument_selector_and_full_width_id() {
    let args = [
        &SPENDER.to_string(),
        "balanceOf",
        &OWNER.to_string(),
        &U256::MAX.to_string(),
    ];
    let method = ERC1155::balanceOfCall {
        owner: OWNER,
        id: U256::MAX,
    };
    let calls = vec![call(SPENDER, method, U256::ZERO)];
    assert_eq!(stdout(evg(&args, "", HEAD, calls)), "0\n");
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
    let bad = evg(&args, "", HEAD, vec![amount(), revert(WETH, decimalsCall)]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("decimals"));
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
    let calls = vec![
        call(token, nameCall, "Collection".into()),
        call(token, symbolCall, "ART".into()),
        revert(token, decimalsCall),
        call(token, totalSupplyCall, U256::from(200)),
        supports(supportsInterfaceCall::SELECTOR, true),
        supports([0xff; 4], false),
        supports(hex!("80ac58cd"), true),
        supports(hex!("d9b67a26"), false),
    ];
    let text = stdout(evg(&[&token.to_string(), "--pretty"], "", HEAD, calls));
    assert!(text.contains("Collection (ART)  ·  ERC-721"));
    assert!(text.contains("200 (raw)"));
    assert!(!text.contains('\x1b'));
}
