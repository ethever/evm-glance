//! Each command starts a fresh process. Only its private cache and mock node persist.
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tempfile::TempDir;
mod common;
use common::Server;

const MISS: &[&str] = &["eth_chainId", "eth_blockNumber", "eth_call"];
const HIT: &[&str] = &["eth_chainId", "eth_blockNumber"];

struct Fixture {
    home: TempDir,
    server: Server,
    node: &'static str,
    head: u64,
    balance: Option<u64>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            server: Server::new(),
            node: "first",
            head: 42,
            balance: Some(7),
        }
    }

    fn configure(&self, settings: &str) {
        let dir = self.home.path().join("evg");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), format!("[cache]\n{settings}")).unwrap();
    }

    fn cache(&self, action: &str) -> Value {
        serde_json::from_str(&self.run(&["cache", action, "--json"], "", &[])).unwrap()
    }

    fn run(&self, args: &[&str], stdin: &str, expected: &[&str]) -> String {
        let home = self.home.path();
        let mut child = Command::new(env!("CARGO_BIN_EXE_evg"))
            .env_clear()
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env(
                "ETH_RPC_URL",
                format!("http://{}/{}", self.server.addr, self.node),
            )
            .args(args)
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

        // Equal stdout alone cannot distinguish a cache hit from a fresh read.
        let mut methods = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("timeout: {args:?} {:?}", child.wait_with_output().unwrap());
            }
            let Some(req) = self.server.recv() else {
                continue;
            };
            assert_eq!(req.uri.path(), format!("/{}", self.node));
            let rpc = &req.rpc;
            let method = rpc["method"].as_str().unwrap();
            methods.push(method.to_owned());
            let reply = match method {
                "eth_chainId" => json!({"result":"0x1"}),
                "eth_blockNumber" => json!({"result":format!("0x{:x}", self.head)}),
                "eth_call" => {
                    assert_eq!(rpc["params"][1], format!("0x{:x}", self.head));
                    match self.balance {
                        Some(n) => json!({"result":format!("0x{n:064x}")}),
                        None => json!({"error":{"code":3, "message":"execution reverted"}}),
                    }
                }
                _ => panic!("unexpected request: {rpc}"),
            };
            req.respond(reply);
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(methods, expected, "{args:?}: {out:?}");
        if self.balance.is_none() && expected.contains(&"eth_call") {
            assert_eq!(out.status.code(), Some(1), "{out:?}");
        } else {
            assert!(out.status.success(), "{args:?}: {out:?}");
        }
        String::from_utf8(out.stdout).unwrap()
    }
}

#[test]
fn latest_rechecks_the_head_but_shares_answers_across_formats_and_aliases() {
    let mut f = Fixture::new();
    assert_eq!(f.run(&["weth", "0", "--raw"], "", MISS), "7\n");
    f.balance = Some(9);
    let json = f.run(&["WETH", "bal", "az", "--json"], "", HIT);
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["field"], "balanceOf");
    assert_eq!(doc["value"], "7");

    // Only the first nonzero owner needs a new call, even within one input stream.
    let weth = "0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2";
    let rows = f.run(&[weth, "balance", "-"], "0x1\n1\n0\nzero\n", MISS);
    assert_eq!(rows, "9\n9\n7\n7\n");
    assert_eq!(f.cache("info")["entries"], 2);

    // Display units also need decimals(). A later pretty view can use that answer.
    f.balance = Some(2);
    let scaled = &["eth_chainId", "eth_blockNumber", "eth_call", "eth_call"];
    assert_eq!(f.run(&["weth", "1", "--units"], "", scaled), "0.02\n");
    let pretty = f.run(&["weth", "1", "--pretty", "--color", "always"], "", HIT);
    assert!(pretty.contains("0.02") && pretty.contains("\x1b["));
}

#[test]
fn block_node_and_token_separate_cache_entries() {
    let mut f = Fixture::new();
    let args = ["weth", "1"];
    f.run(&args, "", MISS);
    f.head += 1;
    f.run(&args, "", MISS);
    f.node = "second";
    f.run(&args, "", MISS);
    f.run(&["dai", "1"], "", MISS);
    assert_eq!(f.cache("info")["entries"], 4);
    assert_eq!(f.cache("clear")["cleared"], 4);
    assert_eq!(f.cache("info")["entries"], 0);
    f.run(&args, "", MISS);
}

#[test]
fn pinned_reads_can_bypass_a_cached_answer_without_replacing_it() {
    let mut f = Fixture::new();
    let info = f.cache("info");
    assert_eq!(info["enabled"], true);
    assert_eq!(info["entries"], 0);
    assert_eq!(info["max_entries"], 1024);
    assert_eq!(info["max_bytes"], 8_388_608);
    assert_eq!(info["ttl_secs"], 43_200);
    let args = ["-c", "1", "-b", "42", "weth", "1"];
    let fresh = &["eth_chainId", "eth_call"];
    assert_eq!(f.run(&args, "", fresh), "7\n");
    assert!(f.home.path().join("cache/evg").is_dir());
    assert!(f.cache("info")["size_bytes"].as_u64().unwrap() > 0);

    f.balance = Some(8);
    let bypass = [&args[..], &["--no-cache"]].concat();
    assert_eq!(f.run(&bypass, "", fresh), "8\n");
    assert_eq!(f.run(&args, "", &[]), "7\n");
}

#[test]
fn failed_and_disabled_reads_leave_no_entries() {
    let mut f = Fixture::new();
    let args = ["weth", "0"];
    f.balance = None;
    assert!(f.run(&args, "", MISS).is_empty());
    assert_eq!(f.cache("info")["entries"], 0);
    f.balance = Some(0);
    f.configure("enabled = false");
    assert_eq!(f.cache("info")["enabled"], false);
    assert_eq!(f.run(&args, "", MISS), "0\n");
    f.configure("enabled = true");
    assert_eq!(f.run(&args, "", MISS), "0\n");
    assert_eq!(f.run(&args, "", HIT), "0\n");
}

#[test]
fn entry_limit_evicts_the_previous_owner() {
    let f = Fixture::new();
    f.configure("max_entries = 1\nmax_bytes = 65536\nttl_secs = 300");
    f.run(&["weth", "1"], "", MISS);
    f.run(&["weth", "2"], "", MISS);
    let info = f.cache("info");
    assert_eq!(info["entries"], 1);
    assert_eq!(info["max_entries"], 1);
    assert_eq!(info["max_bytes"], 65536);
    assert_eq!(info["ttl_secs"], 300);
    f.run(&["weth", "2"], "", HIT);
    f.run(&["weth", "1"], "", MISS);
}
