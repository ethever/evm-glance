//! Shell registration and offline, context-sensitive candidates.
//! The real parser still accepts arbitrary addresses and query aliases.
use std::{collections::BTreeSet, env, ffi::OsString, io};

use clap::{
    Arg, ArgAction, Command, CommandFactory,
    builder::{PossibleValue, PossibleValuesParser},
};
use clap_complete::{ArgValueCandidates, CompleteEnv, CompletionCandidate, env::Shells};
use evm_glance::{CHAINS, TOKENS};

use crate::{Cli, Error, template::Template};

const VARIABLE: &str = "EVG_COMPLETE";
const SHELLS: Shells<'static> = Shells::builtins();
const ACCOUNTS: [&str; 3] = ["0", "zero", "az"];

/// Called before normal argument parsing. A completion request can contain
/// unfinished flags or values and must never start a query or consume stdin.
pub(crate) fn complete() {
    // Skip the extra argv collection and current-directory lookup on a
    // regular invocation.
    if env::var_os(VARIABLE).is_none() {
        return;
    }
    CompleteEnv::with_factory(|| {
        // The shell passes `evg -- evg ...`. Match CompleteEnv's separator
        // handling, retaining the original argv[0] for clap.
        command(env::args_os().skip_while(|s| s != "--").skip(1))
    })
    .var(VARIABLE)
    .completer("evg")
    .complete();
}

/// Print the shell's registration script without loading a config or cache.
pub(crate) fn run(cli: &Cli) -> Option<Result<u8, Error>> {
    if !matches!(cli.token.as_deref(), Some("completions" | "completion")) {
        return None;
    }
    let shell = match cli.query.as_slice() {
        [name] => SHELLS.completer(name),
        _ => None,
    };
    let Some(shell) = shell else {
        let names = SHELLS.names().collect::<Vec<_>>().join("|");
        return Some(Err(Error::Usage(format!(
            "expected evg completions {names}"
        ))));
    };
    Some(
        shell
            .write_registration(VARIABLE, "evg", "evg", "evg", &mut io::stdout().lock())
            .map(|()| 0)
            .map_err(Error::Io),
    )
}

fn symbols(chain: Option<u64>) -> Vec<CompletionCandidate> {
    TOKENS
        .iter()
        .filter(|token| chain.is_none_or(|id| id == token.chain_id))
        .map(|token| token.symbol.to_ascii_lowercase())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(CompletionCandidate::new)
        .collect()
}

fn templates() -> Vec<CompletionCandidate> {
    Template::ALL
        .into_iter()
        .chain([Template::Auto])
        .map(|t| CompletionCandidate::new(t.name()).help(Some(t.description().into())))
        .collect()
}

fn lookup_names() -> Vec<CompletionCandidate> {
    // The same getter can have different arguments in different templates
    // (e.g. balanceOf). A cross-template lookup takes just its name.
    let getters = Template::ALL
        .into_iter()
        .flat_map(Template::getters)
        .map(|&(name, _)| name)
        .collect::<BTreeSet<_>>();
    templates()
        .into_iter()
        .chain(getters.into_iter().map(CompletionCandidate::new))
        .collect()
}

fn entries(chain: Option<u64>) -> Vec<CompletionCandidate> {
    templates()
        .into_iter()
        .chain(["cache", "templates", "completions"].map(CompletionCandidate::new))
        .chain(symbols(chain))
        .collect()
}

/// Let clap handle flags before, between or after the positional arguments.
/// Split the variadic QUERY into individual positions for completion only.
/// This keeps TARGET, getter and getter arguments distinct even when TARGET
/// is an arbitrary contract address rather than a known token symbol.
fn command(words: impl Iterator<Item = OsString>) -> Command {
    let cli = Cli::command().mut_args(|arg| arg.env(None::<&str>));
    let partial = cli.clone().ignore_errors(true).try_get_matches_from(words);
    let chain = partial
        .as_ref()
        .ok()
        .and_then(|m| m.get_one::<u64>("chain"))
        .copied();
    let mut cmd = cli
        .mut_arg("token", |a| {
            a.add(ArgValueCandidates::new(move || entries(chain)))
        })
        .mut_arg("query", |a| a.num_args(1).action(ArgAction::Set))
        .mut_arg("chain", |a| {
            a.value_parser(PossibleValuesParser::new(CHAINS.iter().map(|c| c.name)))
        })
        // Bash expands a bare e* against the current directory while it
        // reads completion results. Offer literal units and common exponents.
        .mut_arg("unit", |a| {
            a.value_parser(["default", "e6", "e8", "e18", "token", "raw"])
        })
        .mut_arg("account", |a| a.value_parser(ACCOUNTS))
        .mut_arg("spender", |a| a.value_parser(ACCOUNTS));

    let Ok(partial) = partial else { return cmd };
    let Some(token) = partial.get_one::<String>("token") else {
        return cmd;
    };
    let mut fields = partial.get_many::<String>("query").into_iter().flatten();
    match token.as_str() {
        "cache" => return cmd.mut_arg("query", |a| a.value_parser(["info", "clear"])),
        "templates" => {
            cmd = cmd.mut_arg("query", |a| a.add(ArgValueCandidates::new(lookup_names)));
            // Only a template name opens a second lookup position. Neither
            // lookup form accepts a contract address or getter arguments.
            if let Some(template) = fields.next().and_then(|s| Template::parse(s)) {
                let names = template.getters().iter().map(|&(name, _)| name);
                cmd = cmd.arg(Arg::new("getter").value_parser(PossibleValuesParser::new(names)));
            }
            return cmd;
        }
        "completions" | "completion" => {
            return cmd.mut_arg("query", |a| {
                a.value_parser(PossibleValuesParser::new(SHELLS.names()))
            });
        }
        _ => {}
    }

    let template = Template::parse(token);
    let getters = template.unwrap_or(Template::Auto).getters();
    let candidates =
        PossibleValuesParser::new(getters.iter().map(|&(name, args)| {
            PossibleValue::new(name).help((!args.is_empty()).then_some(args))
        }));
    if let Some(template) = template {
        fields.next(); // explicit template consumes TARGET before the getter
        if matches!(template, Template::Erc20 | Template::Auto) {
            cmd = cmd.mut_arg("query", |a| {
                a.add(ArgValueCandidates::new(move || symbols(chain)))
            });
        }
        cmd = cmd.arg(Arg::new("getter").value_parser(candidates));
    } else {
        cmd = cmd.mut_arg("query", |a| a.value_parser(candidates));
    }

    if let Some(field) = fields.next()
        && let Some((_, args)) = getters
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(field))
    {
        for param in args.split_ascii_whitespace() {
            let arg = Arg::new(param);
            cmd = cmd.arg(match param {
                "OWNER" | "SPENDER" => arg.value_parser(ACCOUNTS),
                _ => arg,
            });
        }
    }
    cmd
}
