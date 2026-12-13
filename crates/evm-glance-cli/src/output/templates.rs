//! Template discovery never opens the cache or performs a contract read.
//! Keep the existing line-oriented lists usable with cut, grep and fzf.
use super::{Cli, Output, Palette, Template, table};
use crate::getter_help::{GetterHelp, help};
use serde_json::{Value, json};
use std::io::{self, IsTerminal};

const USAGE: &str = "evg templates [TEMPLATE] [GETTER] [-o table|json]";
const PAIR: &str = "0xB4e16d0168e52d35CaCD2c6185b44281Ec28C9Dc";
const POOL: &str = "0x8ad599c3A0ff1De082011EFDDc58f1908eb6e6D8";
const COLLECTION: &str = "0xbc4ca0eda7647a8ab7c2061c2e118a18a936f13d";
const MULTI: &str = "0x495f947276749ce646f68ac8c248420045cb7b5e";

struct Entry {
    template: Template,
    name: &'static str,
    arguments: &'static str,
    doc: GetterHelp,
}

impl Entry {
    fn new(template: Template, (name, arguments): (&'static str, &'static str)) -> Self {
        Self {
            template,
            name,
            arguments,
            doc: help(template, name),
        }
    }

    fn query(&self) -> String {
        format!("{} {}", self.name, self.arguments)
            .trim_end()
            .to_owned()
    }

    fn usage(&self) -> String {
        format!(
            "evg {} {} {}",
            self.template.name(),
            self.template.target(),
            self.query()
        )
    }

    fn example(&self) -> String {
        // Use a matching Ethereum contract for each interface, including
        // auto mode's NFT-only getters. Always pin the network in examples.
        let target = match (self.template, self.name) {
            (Template::UniswapV2, _) => PAIR,
            (Template::UniswapV3, _) => POOL,
            (Template::Erc721, _) | (Template::Auto, "ownerOf" | "tokenURI") => COLLECTION,
            (Template::Erc1155, _) | (Template::Auto, "uri") => MULTI,
            _ => "weth",
        };
        let mut command = format!("evg {} {target} {}", self.template.name(), self.name);
        for arg in self.arguments.split_ascii_whitespace() {
            let sample = match arg {
                "OWNER" | "ID" => "1",
                "SPENDER" => "2",
                "TICK" => "-60",
                "WORD" | "INDEX" => "0",
                "KEY" => "0x0000000000000000000000000000000000000000000000000000000000000000",
                "[ID]" => continue,
                _ => unreachable!("no example for {arg}"),
            };
            command.push(' ');
            command.push_str(sample);
        }
        command.push_str(" -c 1");
        command
    }

    fn json(&self) -> Value {
        json!({
            "template": self.template.name(), "name": self.name, "arguments": self.arguments,
            "returns": self.doc.returns, "description": self.doc.description,
            "signature": self.doc.signature, "usage": self.usage(), "example": self.example(),
        })
    }

    fn detail(&self, p: Palette) -> String {
        format!(
            "{} · {}\n{}\n\n{}    {}\n{}  {}",
            p.value(format!("{}.{}", self.template.name(), self.name)),
            self.doc.description,
            self.doc.signature,
            p.key("Usage"),
            self.usage(),
            p.key("Example"),
            self.example()
        )
    }
}

pub(crate) fn render(cli: &Cli) -> Result<String, String> {
    if cli.raw || cli.units || cli.unit.is_some() || cli.output == Some(Output::Value) {
        return Err(format!("template help has no scalar value. Use {USAGE}"));
    }
    let json = cli.json || cli.output == Some(Output::Json);
    let pretty =
        cli.pretty || cli.output == Some(Output::Table) || (!json && io::stdout().is_terminal());
    let p = if pretty {
        Palette::new(cli.color)
    } else {
        Palette(false)
    };
    match cli.query.as_slice() {
        [] => Ok(all(json, pretty, p)),
        [word] => match Template::parse(word) {
            Some(template) => Ok(list(template, json, pretty, p)),
            None => lookup(word, json, pretty, p),
        },
        [template, getter] => {
            let t = Template::parse(template).ok_or_else(|| {
                format!("unknown template {template:?}. List templates with evg templates")
            })?;
            let Some(field) = t.getter(getter) else {
                return Err(format!(
                    "{} has no getter {getter:?}. See evg templates {}",
                    t.name(),
                    t.name()
                ));
            };
            let entry = Entry::new(t, field);
            Ok(if json {
                entry.json().to_string()
            } else {
                entry.detail(p)
            })
        }
        _ => Err(format!(
            "offline help takes no contract address or method arguments.\n  Help  {USAGE}\n  Read  evg TEMPLATE TARGET GETTER [ARGS...]"
        )),
    }
}

fn all(json: bool, pretty: bool, p: Palette) -> String {
    if json {
        return json!(
            Template::ALL.map(|t| json!({"template":t.name(),"description":t.description()}))
        )
        .to_string();
    }
    if !pretty {
        return Template::ALL
            .iter()
            .map(|t| format!("{}\t{}", t.name(), t.description()))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let mut t = table();
    t.set_header([p.key("template"), p.key("reads")]);
    for template in Template::ALL {
        t.add_row([p.value(template.name()), template.description().to_owned()]);
    }
    format!(
        "{t}\n{}  evg templates uniswap-v2 name\n{}  evg templates name\n{}  evg erc20 weth name",
        p.key("Help"),
        p.key("Find"),
        p.key("Read")
    )
}

fn list(template: Template, json: bool, pretty: bool, p: Palette) -> String {
    let entries = template
        .getters()
        .iter()
        .map(|&field| Entry::new(template, field));
    let name = template.name();
    if json {
        return json!({"template":name, "description":template.description(),
            "getters": entries.map(|entry| entry.json()).collect::<Vec<_>>()})
        .to_string();
    }
    if !pretty {
        return entries
            .map(|entry| {
                if entry.arguments.is_empty() {
                    entry.name.to_owned()
                } else {
                    format!("{}\t{}", entry.name, entry.arguments)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let mut t = table();
    t.set_header([p.key("getter [args]"), p.key("returns"), p.key("meaning")]);
    for entry in entries {
        t.add_row([
            p.value(entry.query()),
            p.key(entry.doc.returns),
            entry.doc.description.to_owned(),
        ]);
    }
    let sample = if template == Template::UniswapV3 {
        "slot0"
    } else {
        "name"
    };
    let example = Entry::new(template, (sample, "")).example();
    format!(
        "{} · {}\n{}     evg {name} {} [GETTER [ARGS...]]\n{t}\n{}     evg templates {name} {sample}\n{}  {example}",
        p.value(name),
        template.description(),
        p.key("Read"),
        template.target(),
        p.key("Help"),
        p.key("Example")
    )
}

fn lookup(word: &str, json: bool, pretty: bool, p: Palette) -> Result<String, String> {
    // Auto is a dispatch mode, so it would duplicate the concrete ERC matches.
    let entries: Vec<_> = Template::ALL
        .into_iter()
        .filter_map(|t| t.getter(word).map(|field| Entry::new(t, field)))
        .collect();
    let Some(first) = entries.first() else {
        return Err(format!(
            "unknown template or getter {word:?}. Try evg templates or evg templates uniswap-v2"
        ));
    };
    if json {
        return Ok(json!(entries.iter().map(Entry::json).collect::<Vec<_>>()).to_string());
    }
    if !pretty {
        return Ok(entries
            .iter()
            .map(|e| {
                format!(
                    "{}\t{}\t{}\t{}\t{}",
                    e.template.name(),
                    e.name,
                    e.arguments,
                    e.doc.returns,
                    e.doc.description
                )
            })
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut t = table();
    t.set_header([p.key("read"), p.key("returns"), p.key("meaning")]);
    for entry in &entries {
        t.add_row([
            p.value(entry.usage()),
            p.key(entry.doc.returns),
            entry.doc.description.to_owned(),
        ]);
    }
    Ok(format!(
        "{t}\n{}  evg templates {} {}",
        p.key("Help"),
        first.template.name(),
        first.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;
    use clap::Parser;

    #[test]
    fn every_example_parses_as_the_advertised_read() {
        for template in Template::ALL.into_iter().chain([Template::Auto]) {
            for &field in template.getters() {
                let entry = Entry::new(template, field);
                let command = entry.example();
                let args = Cli::try_parse_from(command.split_ascii_whitespace()).unwrap();
                assert_eq!(args.token.as_deref(), Some(template.name()), "{command}");
                assert_eq!(args.chain, Some(1), "{command}");
                let (target, words) = args.query.split_first().unwrap();
                evm_glance::resolve(1, target).unwrap();
                let query = Query::parse_for(template, words).unwrap();
                assert_eq!(query.field(), entry.name, "{command}");
            }
        }
    }
}
