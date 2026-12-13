//! Exercise the installed shell protocol, including the offline startup path.
use std::process::Command;

const TARGET: &str = "0x1111111111111111111111111111111111111111";

fn evg() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_evg"));
    // A directory as an explicit config file would fail a normal query. The
    // generic COMPLETE variable must not accidentally switch evg into shell mode.
    cmd.env_clear()
        .env("COMPLETE", "unrelated")
        .env("EVG_CONFIG", env!("CARGO_MANIFEST_DIR"))
        .env("EVG_RPC_URLS", "http://127.0.0.1:1/private-endpoint");
    cmd
}

fn stdout(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("private-endpoint"));
    text
}

fn candidates(shell: &str, words: &[&str]) -> Vec<String> {
    let text = stdout(
        evg()
            .env("EVG_COMPLETE", shell)
            .env("_CLAP_COMPLETE_INDEX", words.len().to_string())
            .args(["--", "evg"])
            .args(words),
    );
    // Zsh separates descriptions with ':', fish and PowerShell use tabs.
    text.lines()
        .map(|line| line.split([':', '\t']).next().unwrap().to_owned())
        .collect()
}

#[test]
fn registration_and_completion_work_offline_in_all_five_shell_protocols() {
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = stdout(evg().args(["completions", shell]));
        assert!(script.contains("EVG_COMPLETE") && script.contains("evg"));
        assert_eq!(candidates(shell, &["erc20", TARGET, "bal"]), ["balanceOf"]);
        assert_eq!(candidates(shell, &["templates", "na"]), ["name"]);
        assert_eq!(
            candidates(shell, &["templates", "v2", "ge"]),
            ["getReserves"]
        );
        assert_eq!(candidates(shell, &["--output", "j"]), ["json"]);
    }
    for args in [
        &["completions"][..],
        &["completions", "invalid"],
        &["completions", "bash", "fish"],
    ] {
        let out = evg().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("evg completions")
        );
    }
}

#[test]
fn lookup_suggests_each_canonical_name_once_and_stops_after_a_getter() {
    let names = candidates("bash", &["templates", ""]);
    for name in [
        "erc20",
        "uniswap-v2",
        "uniswap-v3",
        "name",
        "balanceOf",
        "getReserves",
        "slot0",
    ] {
        assert_eq!(names.iter().filter(|s| *s == name).count(), 1, "{name}");
    }
    assert!(
        !names
            .iter()
            .any(|s| matches!(s.as_str(), "weth" | "bal" | "supply"))
    );
    for words in [
        &["templates", "name", ""][..],
        &["templates", "erc20", "balanceOf", ""],
    ] {
        assert!(candidates("bash", words).iter().all(|s| s.starts_with('-')));
    }
}

#[test]
fn lookup_scopes_getters_to_the_selected_template_across_options() {
    let complete = |words: &[&str]| candidates("bash", words);
    assert_eq!(complete(&["templates", "uniswap-v2", "na"]), ["name"]);
    assert_eq!(complete(&["templates", "erc20", "de"]), ["decimals"]);
    assert_eq!(complete(&["templates", "erc721", "ow"]), ["ownerOf"]);
    assert_eq!(complete(&["templates", "erc1155", "ur"]), ["uri"]);
    assert_eq!(complete(&["templates", "auto", "bal"]), ["balanceOf"]);
    assert_eq!(
        complete(&["-o", "json", "templates", "v3", "sl"]),
        ["slot0"]
    );
    assert_eq!(
        complete(&["templates", "--color", "never", "v2", "ge"]),
        ["getReserves"]
    );
    assert_eq!(
        complete(&["templates", "uniswap-v3", "-o", "json", "tickB"]),
        ["tickBitmap"]
    );
    assert!(complete(&["templates", "v3", "ge"]).is_empty());
    assert!(complete(&["templates", "v2", "sl"]).is_empty());
    assert_eq!(complete(&["templates", "name", "--output", "j"]), ["json"]);
}

#[test]
fn candidates_follow_the_template_target_getter_and_argument_positions() {
    let complete = |words: &[&str]| candidates("bash", words);
    assert_eq!(complete(&["we"]), ["weth"]);
    assert_eq!(complete(&["erc20", "we"]), ["weth"]);
    assert_eq!(complete(&["-c", "bsc", "w"]), ["wbnb"]);
    assert_eq!(complete(&["erc20", "--chain", "1", "we"]), ["weth"]);
    assert_eq!(
        complete(&["templates", "uniswap-"]),
        ["uniswap-v2", "uniswap-v3"]
    );
    assert_eq!(complete(&["completions", "f"]), ["fish"]);
    assert_eq!(complete(&["cache", "cl"]), ["clear"]);
    assert_eq!(complete(&[TARGET, "bal"]), ["balanceOf"]);
    assert_eq!(complete(&["auto", TARGET, "bal"]), ["balanceOf"]);
    assert_eq!(complete(&["erc721", TARGET, "ow"]), ["ownerOf"]);
    assert_eq!(complete(&["erc1155", TARGET, "ur"]), ["uri"]);
    assert!(complete(&["erc20", TARGET, "ow"]).is_empty());
    assert!(complete(&["uniswap-v2", "get"]).is_empty());
    assert_eq!(complete(&["uniswap-v2", TARGET, "get"]), ["getReserves"]);
    assert!(complete(&["uniswap-v3", TARGET, "get"]).is_empty());
    assert_eq!(complete(&["uniswap-v3", TARGET, "sl"]), ["slot0"]);
    assert_eq!(
        complete(&["-c", "ethereum", "erc20", "weth", "balanceOf", "z"]),
        ["zero"]
    );
    assert_eq!(
        complete(&["erc20", TARGET, "allowance", "0", "z"]),
        ["zero"]
    );
    assert!(complete(&["erc1155", TARGET, "balanceOf", "0", "z"]).is_empty());
    assert_eq!(complete(&["weth", "--ref"]), ["--refresh"]);
    assert_eq!(complete(&["--strategy", "round"]), ["round-robin"]);
    assert_eq!(complete(&["--chain", "eth"]), ["ethereum"]);
    assert_eq!(complete(&["weth", "--unit", "t"]), ["token"]);
}

#[cfg(unix)]
#[test]
fn bash_can_source_the_generated_script_and_complete_a_real_command() {
    let bin_dir = std::path::Path::new(env!("CARGO_BIN_EXE_evg"))
        .parent()
        .unwrap();
    let result = Command::new("bash")
        .env_clear()
        .args([
            "--noprofile",
            "--norc",
            "-c",
            r#"
            PATH="$1"
            source <(evg completions bash)
            COMP_WORDS=(evg erc20 weth bal)
            COMP_CWORD=3
            COMP_TYPE=9
            [[ $(complete -p evg) =~ "-F "([^[:space:]]+) ]] || exit 1
            "${BASH_REMATCH[1]}" evg bal weth
            printf '%s\n' "${COMPREPLY[@]}"
        "#,
            "bash",
        ])
        .arg(bin_dir)
        .output();
    if matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return; // The protocol tests above do not require an installed shell.
    }
    let out = result.unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"balanceOf\n");
}
