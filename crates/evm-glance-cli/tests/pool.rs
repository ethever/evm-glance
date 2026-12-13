//! Use separate paths on one loopback server so the test controls response order.
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use alloy::{primitives::hex, sol, sol_types::SolCall};
use serde_json::{Value, json};
mod common;
use common::Server;

sol! {
    function symbol() returns (string);
}

const FIRST: &str = "0x1111111111111111111111111111111111111111";
const SECOND: &str = "0x2222222222222222222222222222222222222222";

enum Node {
    Token(&'static str),
    WrongChain,
    Error,
    Hung,
}

fn symbols(strategy: Option<&str>, nodes: &[Node], tokens: &[&str]) -> (String, Vec<usize>) {
    let server = Server::new();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_evg"));
    cmd.args(["--no-cache", "--chain", "1", "--block", "42"]);
    for i in 0..nodes.len() {
        cmd.arg("-r").arg(format!("http://{}/{i}", server.addr));
    }
    if let Some(strategy) = strategy {
        cmd.args(["--strategy", strategy]);
    }
    let mut child = cmd
        .args(["-", "symbol"])
        .env_remove("ETH_RPC_URL")
        .env("XDG_CONFIG_HOME", env!("CARGO_MANIFEST_DIR"))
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
    writeln!(child.stdin.take().unwrap(), "{}", tokens.join("\n")).unwrap();

    let mut calls = vec![0; nodes.len()];
    let mut stalled = Vec::new();
    let mut winner: Option<(common::Request, Value)> = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!(
                "evg stalled, calls {calls:?}: {:?}",
                child.wait_with_output().unwrap()
            );
        }
        // Release the successful response only after the error was sent and the
        // hung peer was actually queried. No sleep is needed to order the race.
        if !calls.contains(&0)
            && let Some((req, body)) = winner.take()
        {
            req.respond(body);
        }
        let Some(req) = server.recv() else {
            continue;
        };
        let i: usize = req.uri.path().trim_matches('/').parse().unwrap();
        let rpc = &req.rpc;
        let mut body = json!({});
        match rpc["method"].as_str().unwrap() {
            "eth_chainId" => {
                body["result"] = if matches!(nodes[i], Node::WrongChain) {
                    json!("0x89")
                } else {
                    json!("0x1")
                };
            }
            "eth_getCode" => body["result"] = json!("0x6000"),
            "eth_call" => {
                calls[i] += 1;
                assert_eq!(rpc["params"][1], "0x2a");
                let tx = &rpc["params"][0];
                if strategy == Some("round-robin") {
                    assert_eq!(tx["to"], tokens[i]);
                }
                let input = tx.get("input").or_else(|| tx.get("data")).unwrap();
                assert_eq!(input, &hex::encode_prefixed(symbolCall::SELECTOR));
                match nodes[i] {
                    Node::WrongChain => panic!("contract call sent to wrong chain"),
                    Node::Hung => {
                        stalled.push(req);
                        continue;
                    }
                    Node::Error => {
                        body["error"] = json!({"code": -32000, "message": "backend unavailable"});
                    }
                    Node::Token(symbol) => {
                        let bytes = symbolCall::abi_encode_returns(&symbol.to_owned());
                        body["result"] = json!(hex::encode_prefixed(bytes));
                        if strategy == Some("race") {
                            winner = Some((req, body));
                            continue;
                        }
                    }
                }
            }
            _ => panic!("unexpected RPC request: {rpc}"),
        }
        req.respond(body);
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    (String::from_utf8(out.stdout).unwrap(), calls)
}

#[test]
fn default_fallback_retries_an_rpc_error() {
    let nodes = [Node::Error, Node::Token("OK")];
    assert_eq!(symbols(None, &nodes, &[FIRST]), ("OK\n".into(), vec![1, 1]));
}

#[test]
fn fallback_skips_nodes_on_a_different_chain() {
    let nodes = [Node::WrongChain, Node::Token("OK")];
    let result = symbols(Some("fallback"), &nodes, &[FIRST]);
    assert_eq!(result, ("OK\n".into(), vec![0, 1]));
}

#[test]
fn race_ignores_fast_errors_and_does_not_wait_for_a_hung_node() {
    let nodes = [Node::Hung, Node::Error, Node::Token("OK")];
    let result = symbols(Some("race"), &nodes, &[FIRST]);
    assert_eq!(result, ("OK\n".into(), vec![1, 1, 1]));
}

#[test]
fn round_robin_alternates_nodes_across_stdin_tokens() {
    let nodes = [Node::Token("A"), Node::Token("B")];
    let result = symbols(Some("round-robin"), &nodes, &[FIRST, SECOND]);
    assert_eq!(result, ("A\nB\n".into(), vec![1, 1]));
}
