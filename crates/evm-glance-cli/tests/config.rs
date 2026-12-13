//! Each URL path identifies a different source of RPC settings.
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::json;
mod common;
use common::Server;

fn evg(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_evg"));
    cmd.env_clear()
        .env("XDG_CONFIG_HOME", home)
        .arg("--no-cache");
    cmd
}

fn check(server: &Server, cmd: &mut Command, path: &str) {
    let mut child = cmd
        .args(["--block", "42", "-", "decimals"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Two inputs make fallback distinguishable from round-robin.
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"weth\ndai\n")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut calls = 0;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("evg timed out: {:?}", child.wait_with_output().unwrap());
        }
        let Some(req) = server.recv() else {
            continue;
        };
        assert_eq!(req.uri.path(), path);
        let rpc = &req.rpc;
        let result = match rpc["method"].as_str().unwrap() {
            "eth_chainId" => "0x1".to_owned(),
            "eth_getCode" => "0x6000".to_owned(),
            "eth_call" => {
                calls += 1;
                format!("0x{:064x}", 18)
            }
            _ => panic!("unexpected RPC request: {rpc}"),
        };
        req.respond(json!({"result":result}));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(calls, 2, "both reads should reach {path}");
    assert_eq!(out.stdout, b"18\n18\n");
}

#[test]
fn flags_override_environment_then_xdg_chain_settings() {
    let server = Server::new();
    let url = format!("http://{}", server.addr);
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join("evg")).unwrap();
    fs::write(
        home.join("evg/config.toml"),
        format!(
            r#"
        strategy = "round-robin"
        [chains.ethereum]
        strategy = "fallback"
        rpc = ["{url}/file", "{url}/spare"]
    "#
        ),
    )
    .unwrap();

    let legacy = format!("{url}/legacy");
    let env = format!("{url}/env");
    let vars = [("ETH_RPC_URL", &legacy), ("EVG_RPC_URLS", &env)];
    check(&server, &mut evg(home), "/file");
    check(&server, evg(home).env("ETH_RPC_URL", &legacy), "/legacy");
    check(&server, evg(home).envs(vars), "/env");
    for flag in ["--rpc", "-r", "--rpc-url"] {
        let mut cmd = evg(home);
        cmd.envs(vars).arg(flag).arg(format!("{url}/cli"));
        check(&server, &mut cmd, "/cli");
    }
}

#[test]
fn explicit_config_and_no_config_bypass_invalid_default() {
    let server = Server::new();
    let url = format!("http://{}", server.addr);
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join("evg")).unwrap();
    fs::write(home.join("evg/config.toml"), "[invalid").unwrap();
    let bad = evg(home).args(["weth", "address"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("config.toml"));

    let file = home.join("custom.toml");
    fs::write(
        &file,
        format!("[chains.ethereum]\nrpc = [\"{url}/custom\"]"),
    )
    .unwrap();
    check(&server, evg(home).arg("--config").arg(file), "/custom");
    let mut cmd = evg(home);
    cmd.args(["--no-config", "-r", &format!("{url}/cli")]);
    check(&server, &mut cmd, "/cli");
}
