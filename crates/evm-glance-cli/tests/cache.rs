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
const PINNED_MISS: &[&str] = &["eth_chainId", "eth_call"];
const HIT: &[&str] = &[];

struct Fixture {
    home: TempDir,
    server: Server,
    node: &'static str,
    chain_id: u64,
    head: u64,
    balance: Option<u64>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            server: Server::new(),
            node: "first",
            chain_id: 1,
            head: 42,
            balance: Some(7),
        }
    }

    fn configure(&self, settings: &str) {
        let dir = self.home.path().join("evg");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), settings).unwrap();
    }

    fn cache(&self, action: &str) -> Value {
        serde_json::from_str(&self.run(&["cache", action, "--json"], "", &[])).unwrap()
    }

    // Simulate elapsed time without a sleep or changing the system clock.
    // The CLI stores the insertion time in milliseconds and promotes hits
    // independently. Only the private database for this test is modified.
    fn age_entry(&self, seconds: i64) {
        let info = self.cache("info");
        let db = rusqlite::Connection::open(info["path"].as_str().unwrap()).unwrap();
        let changed = db
            .execute("UPDATE entries SET written = written - ?", [seconds * 1000])
            .unwrap();
        assert_eq!(changed, 1);
    }

    fn command(&self) -> Command {
        let home = self.home.path();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_evg"));
        cmd.env_clear()
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env(
                "ETH_RPC_URL",
                format!("http://{}/{}", self.server.addr, self.node),
            );
        cmd
    }

    fn run(&self, args: &[&str], stdin: &str, expected: &[&str]) -> String {
        let mut child = self
            .command()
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
                "eth_chainId" => json!({"result":format!("0x{:x}", self.chain_id)}),
                "eth_blockNumber" => json!({"result":format!("0x{:x}", self.head)}),
                "eth_call" => {
                    assert_eq!(rpc["params"][1], format!("0x{:x}", self.head));
                    let tx = &rpc["params"][0];
                    let data = tx.get("input").or_else(|| tx.get("data")).unwrap();
                    let reply = match data.as_str().unwrap() {
                        "0x313ce567" => Some(2),                          // decimals()
                        s if s.starts_with("0x70a08231") => self.balance, // balanceOf(address)
                        _ => panic!("unexpected contract call: {rpc}"),
                    };
                    match reply {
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
fn latest_hits_skip_rpc_across_formats_and_aliases() {
    let mut f = Fixture::new();
    // The chain is known before lookup, so WETH and its address are equivalent.
    f.configure("chain = 1");
    assert_eq!(f.run(&["weth", "0", "--raw"], "", MISS), "7\n");
    f.balance = Some(9);
    let json = f.run(&["WETH", "bal", "az", "--json"], "", HIT);
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["field"], "balanceOf");
    assert_eq!(doc["value"], "7");
    assert_eq!(doc["cache"]["hit"], true);
    assert!(doc["cache"]["age_secs"].is_u64());

    // Only the first nonzero owner needs a new call, even within one input stream.
    let weth = "0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2";
    let rows = f.run(&[weth, "balance", "-"], "0x1\n1\n0\nzero\n", MISS);
    assert_eq!(rows, "9\n9\n7\n7\n");
    assert_eq!(f.cache("info")["entries"], 2);

    // A scientific table can reuse the original raw answer.
    let args = ["weth", "1", "--pretty", "--unit", "e*", "--color", "always"];
    let pretty = f.run(&args, "", HIT);
    assert!(pretty.contains("9e0") && pretty.contains("\x1b["));
}

#[test]
fn default_and_token_units_share_cached_precision_even_offline() {
    let mut f = Fixture::new();
    // The unformatted snapshot has no precision and cannot satisfy Auto.
    assert_eq!(f.run(&["weth", "1"], "", MISS), "7\n");
    f.balance = Some(1234);
    let args = ["weth", "1", "-o", "value"];
    let scaled = &["eth_chainId", "eth_blockNumber", "eth_call", "eth_call"];
    assert_eq!(f.run(&args, "", scaled), "12.34e2\n");
    assert!(
        f.run(&["weth", "1", "--pretty"], "", HIT)
            .contains("12.34e2")
    );
    assert_eq!(f.run(&["weth", "1", "--units"], "", HIT), "12.34\n");

    // An explicit preference also selects formatted output in a pipe.
    f.configure("[display]\nunit = 'default'");
    let mut cmd = f.command();
    drop(f.server);
    let out = cmd.args(["weth", "1"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"12.34e2\n");
}

#[test]
fn latest_can_report_the_saved_snapshot_when_the_custom_node_is_offline() {
    let mut f = Fixture::new();
    f.chain_id = 31337;
    // No --chain or --block. Both must be recovered from the cached snapshot.
    let token = "0x1111111111111111111111111111111111111111";
    let args = [token, "1", "-o", "json"];
    let fresh = f.run(&args, "", MISS);
    let original: Value = serde_json::from_str(&fresh).unwrap();
    assert_eq!(original["chain_id"], 31337);
    assert_eq!(original["block"], 42);
    assert!(original.get("cache").is_none());
    f.age_entry(30);
    let mut cmd = f.command();
    drop(f.server);
    let out = cmd.args(args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let mut doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cache = doc.as_object_mut().unwrap().remove("cache").unwrap();
    assert_eq!(cache["hit"], true);
    assert!(cache["age_secs"].as_u64().unwrap() >= 30);
    assert_eq!(doc, original);
}

#[test]
fn latest_expires_after_twelve_hours_even_when_read_again() {
    let mut f = Fixture::new();
    let args = ["weth", "1", "-o", "json"];
    f.run(&args, "", MISS);
    f.head = 43;
    f.balance = Some(123);
    // The hit just before expiration must not extend the entry's lifetime.
    f.age_entry(42_000);
    let cached: Value = serde_json::from_str(&f.run(&args, "", HIT)).unwrap();
    assert_eq!(cached["block"], 42);
    assert_eq!(cached["value"], "7");
    assert!(cached["cache"]["age_secs"].as_u64().unwrap() >= 42_000);
    let table = f.run(&["weth", "1", "-o", "table", "--unit", "e*"], "", HIT);
    for (key, value) in [("block", "42"), ("cache", "hit · 11h 40m old")] {
        assert!(
            table
                .lines()
                .any(|line| line.split('│').map(str::trim).eq(["", key, value, ""])),
            "expected {key} = {value} in {table}"
        );
    }
    f.age_entry(1200);
    let fresh: Value = serde_json::from_str(&f.run(&args, "", MISS)).unwrap();
    assert_eq!(fresh["block"], 43);
    assert_eq!(fresh["value"], "123");
    assert!(fresh.get("cache").is_none());
    assert_eq!(f.run(&["weth", "1"], "", HIT), "123\n");
}

#[test]
fn refresh_replaces_latest_only_after_success_and_no_cache_never_writes() {
    let mut f = Fixture::new();
    let args = ["weth", "1"];
    let refresh = ["weth", "1", "--refresh"];
    assert_eq!(f.run(&args, "", MISS), "7\n");
    f.head += 1;
    f.balance = Some(8);
    assert_eq!(f.run(&["weth", "1", "--no-cache"], "", MISS), "8\n");
    assert_eq!(f.run(&args, "", HIT), "7\n");
    assert_eq!(f.run(&refresh, "", MISS), "8\n");
    assert_eq!(f.cache("info")["entries"], 1);
    f.head += 1;
    f.balance = None;
    assert!(f.run(&refresh, "", MISS).is_empty());
    let json = f.run(&["weth", "1", "--json"], "", HIT);
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["block"], 43);
    assert_eq!(doc["value"], "8");
    assert_eq!(doc["cache"]["hit"], true);
}

#[test]
fn display_preferences_and_cli_overrides_reuse_the_cached_integer() {
    let mut f = Fixture::new();
    f.balance = Some(12_340_000_000_000_000_000);
    f.configure("[display]\nunit = 'e18'");
    assert_eq!(f.run(&["weth", "1"], "", MISS), "12.34e18\n");

    // A changed answer from the mock node would expose an unintended reread.
    f.balance = Some(0);
    assert_eq!(
        f.run(&["weth", "1", "--unit", "e20"], "", HIT),
        "0.1234e20\n"
    );
    assert_eq!(
        f.run(&["weth", "1", "--raw"], "", HIT),
        "12340000000000000000\n"
    );
    let json = f.run(&["weth", "1", "--output", "json"], "", HIT);
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["value"], "12340000000000000000");
    f.configure("[display]\nunit = 'e*'");
    assert_eq!(f.run(&["weth", "1", "-o", "value"], "", HIT), "1.234e19\n");
    assert_eq!(f.cache("info")["entries"], 1);
}

#[test]
fn block_node_and_token_separate_cache_entries() {
    let mut f = Fixture::new();
    let args = ["weth", "1"];
    f.run(&args, "", MISS);
    f.head += 1;
    f.run(&["weth", "1", "--block", "43"], "", PINNED_MISS);
    f.run(&args, "", HIT);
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
    assert_eq!(f.run(&args, "", PINNED_MISS), "7\n");
    assert!(f.home.path().join("cache/evg").is_dir());
    assert!(f.cache("info")["size_bytes"].as_u64().unwrap() > 0);

    f.balance = Some(8);
    let bypass = [&args[..], &["--no-cache"]].concat();
    assert_eq!(f.run(&bypass, "", PINNED_MISS), "8\n");
    assert_eq!(f.run(&args, "", HIT), "7\n");
}

#[test]
fn failed_and_disabled_reads_leave_no_entries() {
    let mut f = Fixture::new();
    let args = ["weth", "0"];
    f.balance = None;
    assert!(f.run(&args, "", MISS).is_empty());
    assert_eq!(f.cache("info")["entries"], 0);
    f.balance = Some(0);
    f.configure("[cache]\nenabled = false");
    assert_eq!(f.cache("info")["enabled"], false);
    assert_eq!(f.run(&args, "", MISS), "0\n");
    f.configure("[cache]\nenabled = true");
    assert_eq!(f.run(&args, "", MISS), "0\n");
    assert_eq!(f.run(&args, "", HIT), "0\n");
}

#[test]
fn entry_limit_evicts_the_previous_owner() {
    let f = Fixture::new();
    f.configure("[cache]\nmax_entries = 1\nmax_bytes = 65536\nttl_secs = 300");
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
