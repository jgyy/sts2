//! The analysis scripts, as one program: `scripts NAME ARGS...`. Each script reads its own words (ARGS, passed on as they
//! are, dashes and all); a name may also be written with `_` for `/` and with `.rs` after it.

use clap::{Parser, Subcommand};

pub(crate) mod audit;
pub(crate) mod bosses;
pub(crate) mod crabfight;
pub(crate) mod decklog;
pub(crate) mod demon;
pub(crate) mod demonfight;
pub(crate) mod fightlog;
pub(crate) mod kinfight;
pub(crate) mod knightfight;
pub(crate) mod modelfight;
pub(crate) mod relearn;
pub(crate) mod roomfight;

/// The analysis scripts, as one program.
#[derive(Parser)]
#[command(name = "scripts", disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    script: Script,
}

/// A script's own words, as they were given.
#[derive(clap::Args)]
#[command(disable_help_flag = true)]
struct Words {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<String>,
}

/// The scripts: `about name [alias] => main;`, each a subcommand that hands its words to the script's `main`.
macro_rules! scripts {
    ($($about:literal $variant:ident $name:literal $($alias:literal)? => $main:path;)*) => {
        #[derive(Subcommand)]
        enum Script {
            $(#[command(name = $name, about = $about $(, alias = $alias)?)] $variant(Words),)*
        }

        fn run(script: Script) -> i32 {
            match script {
                $(Script::$variant(Words { words }) => $main(words),)*
            }
        }
    };
}

scripts! {
    "every card, power, relic and monster of both games, and how the bot handles each" AuditCoverage "audit/coverage" "audit_coverage" => audit::coverage::main;
    "cards played for nothing" AuditNoeffect "audit/noeffect" "audit_noeffect" => audit::noeffect::main;
    "card text the parser misreads" AuditParseVsText "audit/parse_vs_text" "audit_parse_vs_text" => audit::parse_vs_text::main;
    "what the model runs do with each card's text" AuditSimcards "audit/simcards" "audit_simcards" => audit::simcards::main;
    "model fights: Aeonglass (act 3 boss)" BossesAeonfight "bosses/aeonfight" "bosses_aeonfight" => bosses::aeonfight::main;
    "model fights: Bowlbug Rock and Bowlbug Nectar (an act 2 hallway fight)" BossesBowlfight "bosses/bowlfight" "bosses_bowlfight" => bosses::bowlfight::main;
    "the first game's act 2 and 3 bosses against the decks the live bot brought" BossesDeckbench "bosses/deckbench" "bosses_deckbench" => bosses::deckbench::main;
    "model fights: the Waterfall Giant (act 1 boss)" BossesGiantfight "bosses/giantfight" "bosses_giantfight" => bosses::giantfight::main;
    "model fights: the Lagavulin Matriarch (act 1 boss)" BossesMatriarchfight "bosses/matriarchfight" "bosses_matriarchfight" => bosses::matriarchfight::main;
    "model fights: the Queen (act 3 boss)" BossesQueenfight "bosses/queenfight" "bosses_queenfight" => bosses::queenfight::main;
    "model fights: the Fool's Sadness in a boss fight" BossesSadfight "bosses/sadfight" "bosses_sadfight" => bosses::sadfight::main;
    "model fights: the Test Subject (act 3 boss)" BossesSubjectfight "bosses/subjectfight" "bosses_subjectfight" => bosses::subjectfight::main;
    "model fights: Crusher and Rocket" Crabfight "crabfight" => crabfight::main;
    "what the decks that fought cheaply held (fights.jsonl)" Decklog "decklog" => decklog::main;
    "the Ancients' every-turn relics at the Knowledge Demon, by perfect play" DemonAncients "demon/ancients" "demon_ancients" => demon::ancients::main;
    "the Knowledge Demon's afflictions, by perfect play" DemonOffers "demon/offers" "demon_offers" => demon::offers::main;
    "what one scaling Power is worth at the Knowledge Demon, by perfect play" DemonScaling "demon/scaling" "demon_scaling" => demon::scaling::main;
    "model fights: the Knowledge Demon, against the best play there is" Demonfight "demonfight" => demonfight::main;
    "read the bot's logs fight by fight" Fightlog "fightlog" => fightlog::main;
    "model fights: the Kin (act 1 boss)" Kinfight "kinfight" => kinfight::main;
    "model fights: the act 3 knights" Knightfight "knightfight" => knightfight::main;
    "rebuild card_stats.json from runs.jsonl" Relearn "relearn" => relearn::main;
    "model fights: an act 2 room against the play that keeps the most HP" Roomfight "roomfight" => roomfight::main;
}

/// `args`: the command line after the program's name. Returns the exit code: the script's, or clap's for help (0) and a
/// name it does not know (2).
pub fn main(mut args: Vec<String>) -> i32 {
    if let Some(name) = args.first_mut() {
        *name = name.trim_end_matches(".rs").to_string();
    }
    match Cli::try_parse_from(std::iter::once("scripts".to_string()).chain(args)) {
        Ok(cli) => run(cli.script),
        Err(e) => {
            let _ = e.print();
            e.exit_code()
        }
    }
}
