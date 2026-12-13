use clap::builder::styling::{AnsiColor, Style};
use evm_glance::{Address, Info, TOKENS, chain, format_amount};
use serde_json::json;
use std::io::{self, IsTerminal, Write};

use crate::{
    Cli,
    query::{Answer, Query},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pretty,
    Json,
    Raw,
    Units,
}

impl Format {
    pub fn choose(cli: &Cli, query: Query) -> Result<Self, &'static str> {
        if cli.units {
            if !query.is_amount() {
                return Err("--units needs balance OWNER, allowance or supply");
            }
            Ok(Self::Units)
        } else if cli.raw {
            if query == Query::Info {
                return Err("--raw needs a single field, e.g. evg weth symbol");
            }
            Ok(Self::Raw)
        } else if cli.json {
            Ok(Self::Json)
        } else if cli.pretty
            || io::stdout().is_terminal() && (query.is_amount() || query == Query::Info)
        {
            Ok(Self::Pretty)
        } else if query == Query::Info {
            Ok(Self::Json)
        } else {
            Ok(Self::Raw)
        }
    }
}

// A contract may return newlines or terminal control sequences in metadata.
// Preserve original strings in JSON, but keep a plain value on one safe line.
fn plain(value: &str) -> String {
    let mut clean = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            clean.extend(c.escape_default());
        } else {
            clean.push(c);
        }
    }
    clean
}

fn style() -> Style {
    if io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none_or(|s| s.is_empty())
        && std::env::var("TERM").as_deref() != Ok("dumb")
    {
        AnsiColor::Cyan.on_default().bold()
    } else {
        Style::new()
    }
}

fn label(id: u64) -> String {
    chain(id).map_or_else(|| format!("chain {id}"), |c| format!("{} ({id})", c.name))
}

fn pretty_info(id: u64, block: Option<u64>, address: Address, info: &Info) -> String {
    let name = info
        .name
        .as_deref()
        .map(plain)
        .unwrap_or_else(|| "Unnamed contract".into());
    let symbol = info
        .symbol
        .as_deref()
        .map(|s| format!(" ({})", plain(s)))
        .unwrap_or_default();
    let network = label(id);
    let protocol = info.protocol.to_string().replace("erc", "ERC-");
    let decimals = info
        .decimals
        .map(|n| n.to_string())
        .unwrap_or_else(|| "—".into());
    let supply = match (info.total_supply, info.decimals) {
        (Some(v), Some(n)) => format_amount(v, n),
        (Some(v), None) => format!("{v} (raw)"),
        _ => "—".into(),
    };
    let accent = style();
    let height = block.map(|b| format!("  ·  block {b}")).unwrap_or_default();
    format!(
        "{accent}{name}{symbol}{accent:#}  ·  {protocol}\n  Network       {network}{height}\n  Contract      {address}\n  Decimals      {decimals}\n  Total supply  {supply}"
    )
}

pub struct Record {
    pub chain_id: u64,
    pub block: Option<u64>,
    pub address: Address,
    pub query: Query,
    pub answer: Answer,
}

impl Record {
    pub fn render(&self, format: Format) -> Result<String, &'static str> {
        let id = self.chain_id;
        let block = self.block;
        let address = self.address;
        let field = self.query.field();
        Ok(match (&self.answer, format) {
            (Answer::Info(info), Format::Pretty) => pretty_info(id, block, address, info),
            (Answer::Info(info), _) => json!({
                "chain_id":id, "block":block, "address":address.to_string(),
                "protocol":info.protocol.to_string(), "name":info.name, "symbol":info.symbol,
                "decimals":info.decimals, "total_supply":info.total_supply.map(|n| n.to_string())
            })
            .to_string(),
            (Answer::Scalar { raw, .. }, Format::Raw) => plain(raw),
            (Answer::Scalar { units, .. }, Format::Units) => units
                .clone()
                .ok_or("decimals() is unavailable, use --raw for base units")?,
            (Answer::Scalar { raw, units }, Format::Pretty) => {
                let accent = style();
                let height = block.map(|b| format!("  ·  block {b}")).unwrap_or_default();
                let value = match units {
                    Some(n) if n != raw => format!("{n}\n  Raw           {raw}"),
                    _ => plain(raw),
                };
                format!(
                    "{accent}{field}{accent:#}  {value}\n  Network       {}{height}\n  Contract      {address}",
                    label(id)
                )
            }
            (Answer::Scalar { raw, .. }, Format::Json) => {
                let mut doc = json!({"chain_id":id, "block":block, "address":address.to_string(),
                    "field":field, "value":raw});
                match self.query {
                    Query::Balance(owner)
                    | Query::MultiBalance(owner, _)
                    | Query::Allowance(owner, _) => doc["owner"] = json!(owner.to_string()),
                    _ => {}
                }
                match self.query {
                    Query::MultiBalance(_, n)
                    | Query::Owner(n)
                    | Query::TokenUri(n)
                    | Query::Uri(n) => doc["token_id"] = json!(n.to_string()),
                    Query::Allowance(_, spender) => doc["spender"] = json!(spender.to_string()),
                    _ => {}
                }
                doc.to_string()
            }
        })
    }
}

pub fn list(cli: &Cli, out: &mut impl Write) -> io::Result<()> {
    let pretty = cli.pretty || !cli.json && !cli.raw && io::stdout().is_terminal();
    if pretty {
        writeln!(out, "{:<10} {:>6}   {:<8}  ADDRESS", "CHAIN", "ID", "TOKEN")?;
    }
    for t in TOKENS
        .iter()
        .filter(|t| cli.chain.is_none_or(|id| id == t.chain_id))
    {
        let name = chain(t.chain_id).expect("built-in network").name;
        if cli.json {
            writeln!(
                out,
                "{}",
                json!({"chain":name, "chain_id":t.chain_id,
                "symbol":t.symbol, "address":t.address.to_string()})
            )?;
        } else if pretty {
            writeln!(
                out,
                "{name:<10} {:>6}   {:<8}  {}",
                t.chain_id, t.symbol, t.address
            )?;
        } else {
            writeln!(out, "{name}\t{}\t{}\t{}", t.chain_id, t.symbol, t.address)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_controls_do_not_create_new_lines() {
        let name = plain("Us💵D\n\x1b[1m\r\t");
        assert!(name.starts_with("Us💵D"));
        assert!(!name.chars().any(char::is_control));
    }
}
