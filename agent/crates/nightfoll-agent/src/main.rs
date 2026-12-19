//! `nightfoll-agent` command line.

use anyhow::Result;
use clap::{Parser, Subcommand};
use nf_config::Config;
use nf_core_types::{Platform, ScriptedSource, Transcript};
use nf_safety::{Answer, Confirmer, FixedConfirmer};
use nightfoll_agent::{
    run_bench, Agent, AgentOptions, ExecutorChoice, StdinConfirmer, StdinSource,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Parser)]
#[command(
    name = "nightfoll-agent",
    version,
    about = "NightFoll voice-to-action agent core (text mode)"
)]
struct Cli {
    /// Config file (default: ~/.config/nightfoll/config.toml, or NIGHTFOLL_CONFIG).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Use the in-process mock executor. Never touches the machine.
    #[arg(long, global = true)]
    mock: bool,
    /// Executor binary to spawn (overrides the config).
    #[arg(long, global = true)]
    executor: Option<PathBuf>,
    /// Planner base URL, for example http://192.168.1.20:8080/v1.
    #[arg(long, global = true)]
    planner_url: Option<String>,
    /// Grounder base URL, for example http://192.168.1.20:8081.
    #[arg(long, global = true)]
    grounder_url: Option<String>,
    /// Planner model id.
    #[arg(long, global = true)]
    planner_model: Option<String>,
    /// Planner system prompt version, 2 or 3 (default 3).
    #[arg(long, global = true)]
    prompt_version: Option<u32>,
    /// Disable the deterministic fast path (always use the planner).
    #[arg(long, global = true)]
    no_fastpath: bool,
    /// Answer yes to every confirmation (scripted runs).
    #[arg(long, global = true)]
    yes: bool,
    /// Print the report as one JSON line instead of text.
    #[arg(long, global = true)]
    json: bool,
    /// Also print logs to stderr.
    #[arg(long, short, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Handle one utterance and exit.
    Run {
        /// The utterance, for example "turn the volume down 20%".
        #[arg(long)]
        text: String,
    },
    /// Read utterances from stdin, one per line (":q" quits).
    Repl,
    /// Check the executor and the planner and grounder hosts, then exit
    /// (status 1 when something required is down).
    Check {
        /// Only probe the model hosts; do not start the executor.
        #[arg(long)]
        hosts_only: bool,
        /// Fail when the grounder host is unreachable (default: warn).
        #[arg(long)]
        require_grounder: bool,
    },
    /// List the tools the planner is offered.
    Tools,
    /// Measure the core's own overhead (fast path, schema validation).
    Bench {
        /// Passes over the phrase corpus.
        #[arg(long, default_value_t = 2000)]
        iterations: usize,
    },
    /// Serve the mock executor over stdio (used by tests and demos).
    #[cfg(feature = "mock")]
    #[command(hide = true)]
    MockExec,
}

fn load_config(cli: &Cli) -> Result<Config> {
    let mut cfg = Config::load(cli.config.as_deref())?;
    if let Some(u) = &cli.planner_url {
        cfg.planner.host.base_url = u.clone();
    }
    if let Some(u) = &cli.grounder_url {
        cfg.grounder.host.base_url = u.clone();
    }
    if let Some(m) = &cli.planner_model {
        cfg.planner.host.model = m.clone();
    }
    if let Some(e) = &cli.executor {
        cfg.executor.path = e.display().to_string();
    }
    if let Some(v) = cli.prompt_version {
        cfg.planner.prompt_version = v;
    }
    if cli.no_fastpath {
        cfg.fastpath.enabled = false;
    }
    cfg.validate()?;
    Ok(cfg)
}

async fn build_agent(cli: &Cli, cfg: Config) -> Result<Agent> {
    let platform = Platform::current();
    let confirmer: Arc<dyn Confirmer> = if cli.yes {
        Arc::new(FixedConfirmer(Answer::Yes))
    } else {
        Arc::new(StdinConfirmer)
    };
    let executor = if cli.mock {
        #[cfg(feature = "mock")]
        {
            ExecutorChoice::Mock(nf_testkit::MockExecutor::new())
        }
        #[cfg(not(feature = "mock"))]
        {
            return Err(anyhow::anyhow!("this build has no mock executor"));
        }
    } else {
        ExecutorChoice::Process {
            path: cfg.executor_path(platform),
            args: cfg.executor.args.clone(),
        }
    };
    Agent::new(
        cfg,
        AgentOptions {
            platform,
            executor,
            confirmer,
        },
    )
    .await
}

fn print_report(r: &nightfoll_agent::RequestReport, json: bool) {
    if json {
        match serde_json::to_string(r) {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("cannot serialise report: {e}"),
        }
    } else {
        print!("{}", r.render());
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    #[cfg(feature = "mock")]
    if matches!(cli.command, Command::MockExec) {
        nf_testkit::MockExecutor::new().serve_stdio().await;
        return Ok(());
    }
    if let Command::Bench { iterations } = &cli.command {
        println!("{}", run_bench(*iterations));
        return Ok(());
    }
    let cfg = load_config(&cli)?;
    let _telemetry = if cfg.telemetry.enabled && !matches!(cli.command, Command::Tools) {
        match nf_telemetry::init(
            &cfg.log_dir(),
            cfg.telemetry.max_file_mb * 1024 * 1024,
            cfg.telemetry.max_files,
            &cfg.telemetry.level,
            cli.verbose,
        ) {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("telemetry disabled: {e}");
                None
            }
        }
    } else {
        None
    };
    if let Command::Check {
        hosts_only: true,
        require_grounder,
    } = &cli.command
    {
        let r = nightfoll_agent::check_hosts(&cfg, *require_grounder).await;
        std::process::exit(finish_check(&r, cli.json)?);
    }
    let agent = build_agent(&cli, cfg).await?;
    let result = dispatch(&cli, &agent).await;
    agent.shutdown().await;
    let code = result?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

fn finish_check(r: &nightfoll_agent::CheckReport, json: bool) -> Result<i32> {
    if json {
        println!("{}", serde_json::to_string(r)?);
    } else {
        print!("{}", r.render());
    }
    Ok(if r.ok() { 0 } else { 1 })
}

async fn dispatch(cli: &Cli, agent: &Agent) -> Result<i32> {
    let mut code = 0;
    match &cli.command {
        Command::Run { text } => {
            let mut src = ScriptedSource::from_lines([text.clone()]);
            let mut failed = false;
            agent
                .run_source(&mut src, |r| {
                    print_report(r, cli.json);
                    failed |= !r.succeeded() && r.reply.is_none();
                })
                .await?;
            if failed {
                code = 2;
            }
        }
        Command::Repl => {
            eprintln!(
                "nightfoll text mode. Type a request, \":q\" to quit, \":tools\" to list tools."
            );
            let mut src = StdinSource::new();
            loop {
                use nf_core_types::TranscriptSource;
                let Some(t) = src.next_transcript().await? else {
                    break;
                };
                match t.text.as_str() {
                    ":q" | ":quit" => break,
                    ":tools" => {
                        println!("{}", agent.planner().tools().names().join(" "));
                    }
                    _ => print_report(&agent.handle(Transcript::from_text(t.text)).await, cli.json),
                }
            }
        }
        Command::Check {
            require_grounder, ..
        } => {
            let r = nightfoll_agent::check_agent(agent, *require_grounder).await?;
            code = finish_check(&r, cli.json)?;
        }
        Command::Tools => {
            for n in agent.planner().tools().names() {
                println!("{n}");
            }
        }
        Command::Bench { .. } => {}
        #[cfg(feature = "mock")]
        Command::MockExec => {}
    }
    Ok(code)
}
