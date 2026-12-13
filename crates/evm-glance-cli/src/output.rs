use AnsiColor::{Cyan, Green, Magenta, Red, Yellow};
use clap::{ColorChoice, builder::styling::AnsiColor};
use comfy_table::{
    ContentArrangement, ContentLineStyle, LineStyle, Table, presets::UTF8_FULL_CONDENSED,
};
use evm_glance::{
    Address, AmountFormat, Info, Overview, Protocol, ProxyStyle, TOKENS, U256, chain,
};
use serde_json::json;
use std::fmt::Display;
use std::io::{self, IsTerminal, Write};

use crate::{
    Cli, Output,
    query::{Answer, Metadata, Query, Summary},
    template::Template,
    view,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pretty,
    Json,
    Raw,
    Value,
}

impl Format {
    pub fn choose(cli: &Cli, query: Query, configured_unit: bool) -> Result<Self, &'static str> {
        if cli.units {
            if !query.is_quantity() {
                return Err("--units needs balanceOf OWNER, allowance or totalSupply");
            }
            Ok(Self::Value)
        } else if cli.raw {
            if query.is_group() {
                return Err("--raw needs a single field, e.g. evg weth symbol");
            }
            Ok(Self::Raw)
        } else if cli.output == Some(Output::Value) {
            if query.is_group() {
                return Err("--output value needs a field, e.g. evg weth balanceOf 0 -o value");
            }
            Ok(Self::Value)
        } else if cli.json || cli.output == Some(Output::Json) {
            Ok(Self::Json)
        } else if cli.pretty || cli.output == Some(Output::Table) || io::stdout().is_terminal() {
            Ok(Self::Pretty)
        } else if query.is_group() {
            Ok(Self::Json)
        } else if configured_unit {
            Ok(Self::Value)
        } else {
            // Preserve the automatic pipe contract unless the caller selects
            // a unit or explicitly asks for a formatted value.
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
        record.cache_json(&mut doc);
        doc.to_string()
    }

    fn pretty(&self, r: &Record, p: Palette, unit: AmountFormat) -> String {
        let (info, extra) = self.parts();
        let mut t = table();
        let protocol = info.protocol.to_string().replace("erc", "ERC-");
        t.set_header([p.key("protocol"), p.paint(protocol, Cyan, true)]);
        r.context(&mut t, p);
        // Keep a stable set of fields. Missing is distinct from a returned
        // zero amount, false flag or zero address. Escape contract strings
        // before adding our own terminal styles.
        let missing = || p.paint("—", AnsiColor::BrightBlack, false);
        // NFT token units count indivisible items. Automatic units use only
        // observed decimals; absent metadata falls back to scientific notation.
        let decimals = if unit == AmountFormat::Token
            && matches!(info.protocol, Protocol::Erc721 | Protocol::Erc1155)
        {
            Some(0)
        } else {
            info.decimals
        };
        let amount = |v| unit.format(v, decimals).ok();
        let optional_amount =
            |v: Option<_>| v.and_then(amount).map_or_else(missing, |v| p.value(v));
        let optional_address = |v: Option<_>| v.map_or_else(missing, |a| p.address(a));
        t.add_row([
            p.key("name"),
            info.name
                .as_deref()
                .map_or_else(missing, |v| p.value(plain(v))),
        ]);
        t.add_row([
            p.key("symbol"),
            info.symbol
                .as_deref()
                .map_or_else(missing, |v| p.value(plain(v))),
        ]);
        t.add_row([
            p.key("decimals"),
            info.decimals.map_or_else(missing, |n| n.to_string()),
        ]);
        t.add_row([p.key("totalSupply"), optional_amount(info.total_supply)]);
        if let Some(a) = &self.account {
            t.add_row([p.key("account"), p.address(a.address)]);
            t.add_row([
                p.key("balanceOf(account)"),
                optional_amount(Some(a.balance)),
            ]);
            if let Some((spender, v)) = a.approval {
                t.add_row([p.key("spender"), p.address(spender)]);
                t.add_row([
                    p.key("allowance(account,spender)"),
                    optional_amount(Some(v)),
                ]);
            }
        }
        if let Some(o) = extra {
            t.add_row([p.key("balanceOf(self)"), optional_amount(o.self_balance)]);
            let ext = |label| p.paint(label, Magenta, false);
            t.add_row([ext("codeSize"), format!("{} bytes", o.code_size)]);
            t.add_row([
                ext("version"),
                o.version.as_deref().map_or_else(missing, plain),
            ]);
            let paused = o.paused.map_or_else(missing, |v| {
                if v {
                    p.paint("true", Red, true)
                } else {
                    p.value("false")
                }
            });
            t.add_row([ext("paused"), paused]);
            t.add_row([ext("cap"), optional_amount(o.cap)]);
            t.add_row([ext("owner"), optional_address(o.owner)]);
            let layout = o.proxy_style.map_or_else(missing, |style| match style {
                ProxyStyle::Erc1967 => "ERC-1967".into(),
                ProxyStyle::ZeppelinOs => "ZeppelinOS".into(),
            });
            t.add_row([ext("proxy.layout"), layout]);
            t.add_row([
                ext("proxy.implementation"),
                optional_address(o.implementation),
            ]);
            t.add_row([ext("proxy.admin"), optional_address(o.admin)]);
            if o.incomplete {
                t.add_row([ext("incomplete"), p.paint("true", Yellow, true)]);
            }
        }
        t.to_string()
    }
}

pub struct Record {
    pub template: Template,
    pub chain_id: u64,
    pub block: Option<u64>,
    pub cache_age_secs: Option<u64>,
    pub address: Address,
    pub query: Query,
    pub answer: Answer,
}

impl Record {
    fn context(&self, table: &mut Table, p: Palette) {
        if self.template != Template::Auto && !(self.template.is_pool() && self.query.is_info()) {
            table.add_row([p.key("template"), p.key(self.template.name())]);
        }
        let id = self.chain_id;
        let network = chain(id).map_or_else(|| id.to_string(), |c| format!("{} ({id})", c.name));
        table.add_row([p.key("chain"), network]);
        if let Some(b) = self.block {
            table.add_row([p.key("block"), b.to_string()]);
        }
        if let Some(secs) = self.cache_age_secs {
            let age = if secs >= 3600 {
                format!("{}h {}m", secs / 3600, secs % 3600 / 60)
            } else if secs >= 60 {
                format!("{}m {}s", secs / 60, secs % 60)
            } else {
                format!("{secs}s")
            };
            table.add_row([
                p.key("cache"),
                p.paint(format!("hit · {age} old"), AnsiColor::BrightBlack, false),
            ]);
        }
        if self.query != Query::Address {
            table.add_row([p.key("address"), p.address(self.address)]);
        }
    }

    fn cache_json(&self, doc: &mut serde_json::Value) {
        if self.template != Template::Auto {
            doc["template"] = json!(self.template.name());
        }
        if let Some(age_secs) = self.cache_age_secs {
            doc["cache"] = json!({"hit":true, "age_secs":age_secs});
        }
    }

    fn scalar(&self, p: Palette, value: &str) -> String {
        // Resolve backwards only through the chain-scoped registry. A symbol()
        // returned by an arbitrary contract is not a trusted token alias.
        let token = TOKENS
            .iter()
            .find(|tkn| tkn.chain_id == self.chain_id && tkn.address == self.address)
            .map_or_else(
                || self.address.to_string(),
                |tkn| tkn.symbol.to_ascii_lowercase(),
            );
        let token = if self.template.is_pool() {
            self.template.name().to_owned()
        } else {
            token
        };
        let call = p.paint(format!("{token}.{}", self.query.field()), Cyan, true);
        let args = match self.query {
            Query::Balance(a) => format!(" {}", p.address(a)),
            Query::Allowance(a, s) => format!(" {} {}", p.address(a), p.address(s)),
            Query::MultiBalance(a, id) => format!(" {} {id}", p.address(a)),
            Query::Owner(id) | Query::TokenUri(id) | Query::Uri(id) => format!(" {id}"),
            Query::Pool(query) => query
                .argument()
                .map_or_else(String::new, |a| format!(" {a}")),
            _ => String::new(),
        };
        let value = p.value(plain(value));
        let mut t = table();
        self.context(&mut t, p);
        format!("{call}{args} = {value}\n{t}")
    }

    pub fn render(
        &self,
        format: Format,
        color: ColorChoice,
        unit: AmountFormat,
    ) -> Result<String, &'static str> {
        let id = self.chain_id;
        let block = self.block;
        let address = self.address;
        let field = self.query.field();
        Ok(match (&self.answer, format) {
            (Answer::View(fields), Format::Pretty) => {
                let p = Palette::new(color);
                let mut t = table();
                let title = if self.query.is_info() {
                    self.template.name().to_owned()
                } else {
                    format!(
                        "{}.{}{}",
                        self.template.name(),
                        field,
                        match self.query {
                            Query::Pool(q) =>
                                q.argument().map_or_else(String::new, |a| format!(" {a}")),
                            _ => String::new(),
                        }
                    )
                };
                t.set_header([
                    p.key(if self.query.is_info() {
                        "template"
                    } else {
                        "query"
                    }),
                    p.value(title),
                ]);
                self.context(&mut t, p);
                for (name, value) in view::rows(fields) {
                    let displayed = match value {
                        view::Value::Address(a) => p.address(*a),
                        _ => value.display(unit).map_or_else(
                            || p.paint("—", AnsiColor::BrightBlack, false),
                            |s| p.value(plain(&s)),
                        ),
                    };
                    let name = match name.as_str() {
                        "balanceOfSelf" => "balanceOf(self)",
                        "token0.address" => "token0",
                        "token1.address" => "token1",
                        "token0.balance" => "token0.balanceOf(pool)",
                        "token1.balance" => "token1.balanceOf(pool)",
                        _ => &name,
                    };
                    t.add_row([p.key(name), displayed]);
                }
                t.to_string()
            }
            (Answer::View(fields), _) => {
                let data = view::json(fields);
                let mut doc = if self.query.is_info() {
                    data
                } else {
                    json!({"field":field,"value":data})
                };
                doc["chain_id"] = json!(id);
                doc["block"] = json!(block);
                doc["address"] = json!(address.to_string());
                if let Query::Pool(q) = self.query
                    && let Some(a) = q.argument()
                {
                    doc["argument"] = json!(a);
                }
                self.cache_json(&mut doc);
                doc.to_string()
            }
            (Answer::Info(info), Format::Pretty) => info.pretty(self, Palette::new(color), unit),
            (Answer::Info(info), _) => info.json(self),
            (Answer::Scalar { raw, .. }, Format::Raw) => plain(raw),
            (Answer::Scalar { raw, decimals }, Format::Value | Format::Pretty) => {
                let value = if self.query.is_quantity() {
                    let amount = raw.parse::<U256>().map_err(|_| "invalid cached amount")?;
                    // ERC-1155 token units are whole items. Do not mistake
                    // that convention for a returned decimals() value.
                    let decimals = if unit == AmountFormat::Token
                        && (matches!(self.query, Query::MultiBalance(..))
                            || self.template == Template::Erc721)
                    {
                        Some(0)
                    } else {
                        *decimals
                    };
                    unit.format(amount, decimals).map_err(
                        |_| "decimals() is unavailable; use --unit 'e*', --unit e18, or --unit raw",
                    )?
                } else {
                    plain(raw)
                };
                if format == Format::Pretty {
                    self.scalar(Palette::new(color), &value)
                } else {
                    value
                }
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
                    Query::Pool(q) => {
                        if let Some(a) = q.argument() {
                            doc["argument"] = json!(a)
                        }
                    }
                    _ => {}
                }
                self.cache_json(&mut doc);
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

pub fn templates(chosen: Option<Template>, json: bool, pretty: bool, color: ColorChoice) -> String {
    let p = Palette::new(color);
    if let Some(template) = chosen {
        if json {
            return serde_json::json!({"template":template.name(),"description":template.description(),
                "getters":template.getters().iter().map(|(name,args)|serde_json::json!({"name":name,"arguments":args})).collect::<Vec<_>>()}).to_string();
        }
        if pretty {
            let mut t = table();
            t.set_header([p.key("getter"), p.key("arguments")]);
            for (name, args) in template.getters() {
                t.add_row([p.value(name), args.to_string()]);
            }
            return format!(
                "{} · {}\n{t}",
                p.value(template.name()),
                template.description()
            );
        }
        return template
            .getters()
            .iter()
            .map(|(name, args)| {
                if args.is_empty() {
                    name.to_string()
                } else {
                    format!("{name}\t{args}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if json {
        return serde_json::json!(
            Template::ALL
                .map(|t| serde_json::json!({"template":t.name(),"description":t.description()}))
        )
        .to_string();
    }
    if pretty {
        let mut t = table();
        t.set_header([p.key("template"), p.key("reads")]);
        for template in Template::ALL {
            t.add_row([p.value(template.name()), template.description().to_owned()]);
        }
        return t.to_string();
    }
    Template::ALL
        .iter()
        .map(|t| format!("{}\t{}", t.name(), t.description()))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn list(cli: &Cli, out: &mut impl Write) -> io::Result<()> {
    let json = cli.json || cli.output == Some(Output::Json);
    let pretty = cli.pretty
        || cli.output == Some(Output::Table)
        || !json && !cli.raw && cli.output != Some(Output::Value) && io::stdout().is_terminal();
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
        if json {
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
