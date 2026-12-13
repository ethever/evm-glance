use AnsiColor::{Cyan, Green, Magenta, Red, Yellow};
use clap::{ColorChoice, builder::styling::AnsiColor};
use comfy_table::{
    ContentArrangement, ContentLineStyle, LineStyle, Table, presets::UTF8_FULL_CONDENSED,
};
use evm_glance::{Address, Info, Overview, ProxyStyle, TOKENS, chain, format_amount};
use serde_json::json;
use std::fmt::Display;
use std::io::{self, IsTerminal, Write};
use thousands::Separable;

use crate::{
    Cli,
    query::{Answer, Metadata, Query, Summary},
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
                return Err("--units needs balanceOf OWNER, allowance or totalSupply");
            }
            Ok(Self::Units)
        } else if cli.raw {
            if query == Query::Info {
                return Err("--raw needs a single field, e.g. evg weth symbol");
            }
            Ok(Self::Raw)
        } else if cli.json {
            Ok(Self::Json)
        } else if cli.pretty || io::stdout().is_terminal() {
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

#[derive(Clone, Copy)]
struct Palette(bool);

impl Palette {
    fn new(choice: ColorChoice) -> Self {
        Self(match choice {
            ColorChoice::Auto => {
                io::stdout().is_terminal()
                    && std::env::var_os("NO_COLOR").is_none_or(|s| s.is_empty())
                    && std::env::var("TERM").as_deref() != Ok("dumb")
            }
            ColorChoice::Always => true,
            ColorChoice::Never => false,
        })
    }

    fn paint(self, text: impl Display, color: AnsiColor, bold: bool) -> String {
        if !self.0 {
            return text.to_string();
        }
        let style = color.on_default();
        let style = if bold { style.bold() } else { style };
        format!("{style}{text}{style:#}")
    }

    fn key(self, text: &str) -> String {
        self.paint(text, Cyan, false)
    }

    fn value(self, value: impl Display) -> String {
        self.paint(value, Green, true)
    }

    fn address(self, address: Address) -> String {
        self.paint(address, Yellow, false)
    }
}

fn table() -> Table {
    let mut t = Table::new();
    // Some pseudo-terminals report zero columns. Keep redirected --pretty
    // output deterministic and wrap only on actual narrow terminals.
    let width = t.width().filter(|n| *n > 0).unwrap_or(96).clamp(24, 120);
    let lines = ContentLineStyle::new('│', '│', '│');
    t.load_style(
        UTF8_FULL_CONDENSED
            .top_border(LineStyle::new('╭', '─', '┬', '╮'))
            .bottom_border(LineStyle::new('╰', '─', '┴', '╯'))
            .header_separator(LineStyle::new('├', '─', '┼', '┤'))
            .content_lines(lines)
            .header_lines(lines),
    )
    .set_content_arrangement(ContentArrangement::Dynamic)
    .set_width(width);
    t
}

impl Summary {
    fn parts(&self) -> (&Info, Option<&Overview>) {
        match &self.data {
            Metadata::Basic(i) => (i, None),
            Metadata::Extended(o) => (&o.info, Some(o)),
        }
    }

    fn json(&self, record: &Record) -> String {
        let (info, extra) = self.parts();
        let mut doc = json!({
            "chain_id":record.chain_id, "block":record.block, "address":record.address.to_string(),
            "protocol":info.protocol.to_string(), "name":info.name, "symbol":info.symbol,
            "decimals":info.decimals, "total_supply":info.total_supply.map(|n| n.to_string())
        });
        // Additional keys are opt-in. Keep uint256 values as decimal strings
        // so that consumers can process them without a loss of precision.
        if let Some(o) = extra {
            doc["code_size"] = json!(o.code_size);
            doc["self_balance"] = json!(o.self_balance.map(|n| n.to_string()));
            doc["cap"] = json!(o.cap.map(|n| n.to_string()));
            doc["owner"] = json!(o.owner.map(|a| a.to_string()));
            doc["paused"] = json!(o.paused);
            doc["version"] = json!(o.version);
            doc["proxy_style"] = json!(o.proxy_style);
            doc["implementation"] = json!(o.implementation.map(|a| a.to_string()));
            doc["admin"] = json!(o.admin.map(|a| a.to_string()));
            doc["incomplete"] = json!(o.incomplete);
        }
        if let Some(a) = &self.account {
            doc["account"] =
                json!({"address": a.address.to_string(), "balance":a.balance.to_string()});
            if let Some((spender, amount)) = a.approval {
                doc["account"]["spender"] = json!(spender.to_string());
                doc["account"]["allowance"] = json!(amount.to_string());
            }
        }
        doc.to_string()
    }

    fn pretty(&self, r: &Record, p: Palette) -> String {
        let (info, extra) = self.parts();
        let mut t = table();
        let name = plain(info.name.as_deref().unwrap_or("Unnamed contract"));
        let symbol = info.symbol.as_deref().map(plain).unwrap_or_default();
        let title = if symbol.is_empty() {
            name
        } else {
            format!("{name} ({symbol})")
        };
        let protocol = info.protocol.to_string().replace("erc", "ERC-");
        t.set_header([p.paint(protocol, Cyan, true), p.paint(title, Green, true)]);
        r.context(&mut t, p);
        let amount = |v| match info.decimals {
            Some(n) => {
                let digits = format_amount(v, n).separate_with_commas();
                if symbol.is_empty() {
                    digits
                } else {
                    format!("{digits} {symbol}")
                }
            }
            None => format!("{v} (raw)"),
        };
        if let Some(n) = info.decimals {
            t.add_row([p.key("Decimals"), n.to_string()]);
        }
        if let Some(v) = info.total_supply {
            t.add_row([p.key("Total supply"), p.value(amount(v))]);
        }
        if let Some(a) = &self.account {
            t.add_row([p.key("Account"), p.address(a.address)]);
            t.add_row([p.key("Balance"), p.value(amount(a.balance))]);
            if let Some((spender, v)) = a.approval {
                t.add_row([p.key("Spender"), p.address(spender)]);
                t.add_row([p.key("Allowance"), p.value(amount(v))]);
            }
        }
        if let Some(o) = extra {
            if let Some(v) = o.self_balance {
                t.add_row([p.key("Contract holds"), amount(v)]);
            }
            let ext = |label| p.paint(label, Magenta, false);
            t.add_row([
                ext("Runtime code"),
                format!("{} bytes", o.code_size.separate_with_commas()),
            ]);
            if let Some(v) = &o.version {
                t.add_row([ext("Version"), plain(v)]);
            }
            if let Some(paused) = o.paused {
                let status = if paused {
                    p.paint("Yes", Red, true)
                } else {
                    p.value("No")
                };
                t.add_row([ext("Paused"), status]);
            }
            if let Some(v) = o.cap {
                t.add_row([ext("Supply cap"), amount(v)]);
            }
            if let Some(a) = o.owner {
                t.add_row([ext("Owner"), p.address(a)]);
            }
            if let Some(style) = o.proxy_style {
                let layout = match style {
                    ProxyStyle::Erc1967 => "ERC-1967",
                    ProxyStyle::ZeppelinOs => "ZeppelinOS",
                };
                t.add_row([ext("Proxy layout"), layout.to_owned()]);
            }
            if let Some(a) = o.implementation {
                t.add_row([ext("Implementation"), p.address(a)]);
            }
            if let Some(a) = o.admin {
                t.add_row([ext("Proxy admin"), p.address(a)]);
            }
            if o.incomplete {
                t.add_row([ext("RPC"), p.paint("Some extra reads failed", Yellow, true)]);
            }
        }
        t.to_string()
    }
}

pub struct Record {
    pub chain_id: u64,
    pub block: Option<u64>,
    pub address: Address,
    pub query: Query,
    pub answer: Answer,
}

impl Record {
    fn context(&self, table: &mut Table, p: Palette) {
        let id = self.chain_id;
        let mut network =
            chain(id).map_or_else(|| format!("chain {id}"), |c| format!("{} ({id})", c.name));
        if let Some(b) = self.block {
            network.push_str(&format!("  ·  block {}", b.separate_with_commas()));
        }
        table.add_row([p.key("Network"), network]);
        if self.query != Query::Address {
            table.add_row([p.key("Contract"), p.address(self.address)]);
        }
    }

    fn scalar(&self, p: Palette, raw: &str, units: Option<&str>) -> String {
        // Resolve backwards only through the chain-scoped registry. A symbol()
        // returned by an arbitrary contract is not a trusted token alias.
        let token = TOKENS
            .iter()
            .find(|tkn| tkn.chain_id == self.chain_id && tkn.address == self.address)
            .map_or_else(
                || self.address.to_string(),
                |tkn| tkn.symbol.to_ascii_lowercase(),
            );
        let call = p.paint(format!("{token}.{}", self.query.field()), Cyan, true);
        let args = match self.query {
            Query::Balance(a) => format!(" {}", p.address(a)),
            Query::Allowance(a, s) => format!(" {} {}", p.address(a), p.address(s)),
            Query::MultiBalance(a, id) => format!(" {} {id}", p.address(a)),
            Query::Owner(id) | Query::TokenUri(id) | Query::Uri(id) => format!(" {id}"),
            _ => String::new(),
        };
        let value = p.value(units.map_or_else(|| plain(raw), |v| plain(v).separate_with_commas()));
        let mut t = table();
        if units.is_some_and(|n| n != raw) {
            t.add_row([p.key("Raw"), plain(raw)]);
        }
        self.context(&mut t, p);
        format!("{call}{args} = {value}\n{t}")
    }

    pub fn render(&self, format: Format, color: ColorChoice) -> Result<String, &'static str> {
        let id = self.chain_id;
        let block = self.block;
        let address = self.address;
        let field = self.query.field();
        Ok(match (&self.answer, format) {
            (Answer::Info(info), Format::Pretty) => info.pretty(self, Palette::new(color)),
            (Answer::Info(info), _) => info.json(self),
            (Answer::Scalar { raw, .. }, Format::Raw) => plain(raw),
            (Answer::Scalar { units, .. }, Format::Units) => units
                .as_deref()
                .map(plain)
                .ok_or("decimals() is unavailable, use --raw for base units")?,
            (Answer::Scalar { raw, units }, Format::Pretty) => {
                self.scalar(Palette::new(color), raw, units.as_deref())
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

pub fn cache_info(info: &serde_json::Value, color: ColorChoice) -> String {
    let p = Palette::new(color);
    let mut t = table();
    let status = if info["enabled"] == true {
        "Enabled"
    } else {
        "Disabled"
    };
    t.set_header([p.key("Cache"), p.value(status)]);
    t.add_row([
        p.key("Entries"),
        format!("{} / {}", info["entries"], info["max_entries"]),
    ]);
    t.add_row([
        p.key("Storage"),
        format!("{} / {} bytes", info["size_bytes"], info["max_bytes"]),
    ]);
    t.add_row([p.key("Lifetime"), format!("{} s", info["ttl_secs"])]);
    t.add_row([p.key("File"), plain(info["path"].as_str().unwrap_or("—"))]);
    t.to_string()
}

pub fn list(cli: &Cli, out: &mut impl Write) -> io::Result<()> {
    let pretty = cli.pretty || !cli.json && !cli.raw && io::stdout().is_terminal();
    let p = Palette::new(cli.color);
    let mut t = table();
    if pretty {
        t.set_header(["Chain", "ID", "Token", "Address"].map(|s| p.paint(s, Cyan, true)));
    }
    for tkn in TOKENS
        .iter()
        .filter(|tkn| cli.chain.is_none_or(|id| id == tkn.chain_id))
    {
        let name = chain(tkn.chain_id).expect("built-in network").name;
        if cli.json {
            writeln!(
                out,
                "{}",
                json!({"chain":name, "chain_id":tkn.chain_id,
                "symbol":tkn.symbol, "address":tkn.address.to_string()})
            )?;
        } else if pretty {
            t.add_row([
                name.to_owned(),
                tkn.chain_id.to_string(),
                p.value(tkn.symbol),
                p.address(tkn.address),
            ]);
        } else {
            writeln!(
                out,
                "{name}\t{}\t{}\t{}",
                tkn.chain_id, tkn.symbol, tkn.address
            )?;
        }
    }
    if pretty {
        writeln!(out, "{t}")?;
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
