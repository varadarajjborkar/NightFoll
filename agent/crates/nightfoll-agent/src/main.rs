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
    /// Planner system prompt version, 2, 3 or 4 (default 3).
    #[arg(long, global = true)]
    prompt_version: Option<u32>,
    /// Add the OS terms section to the planner prompt (config planner.os_knowledge). Use
    /// `--os-knowledge=false` to turn it off for one run.
    #[arg(long, global = true, num_args = 0..=1, default_missing_value = "true")]
    os_knowledge: Option<bool>,
    /// Pretend to run on this platform (macos or windows). Needs --mock; for evals.
    #[arg(long, global = true)]
    platform: Option<String>,
    /// Describe the mock machine in a JSON file (windows, tabs, installed
    /// apps; see MockState). Needs --mock.
    #[arg(long, global = true)]
    mock_state: Option<PathBuf>,
    /// Build the machine context for the planner (config context.machine).
    #[arg(long, global = true)]
    machine: bool,
    /// Run unambiguous references without the planner (config context.ref_fast).
    #[arg(long, global = true)]
    ref_fast: bool,
    /// Leave out the open-apps line when the request names an app that is not
    /// running (config context.hide_unlisted).
    #[arg(long, global = true)]
    hide_unlisted: bool,
    /// Turn the session memory off (config context.memory.enabled).
    #[arg(long, global = true)]
    no_memory: bool,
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
    /// Listen on the microphone and run each spoken request (local Parakeet STT,
    /// automatic end of turn; Ctrl-C quits). Built with `--features voice`.
    #[cfg(feature = "voice")]
    Listen {
        /// Speech models directory holding the Parakeet folder and silero_vad.onnx.
        #[arg(long, default_value = "~/nightfoll-data/voice/models")]
        models: String,
        /// Parakeet model folder inside `models`.
        #[arg(long, default_value = "parakeet-v3-int8")]
        stt_model: String,
        /// Use a loopback STT server instead of in-process Parakeet, for example
        /// `http://127.0.0.1:8765` for Bark 3.0 Pro (`evals/stt/bark_server.py`).
        #[arg(long)]
        stt_url: Option<String>,
        /// Extra names to snap misheard words to, comma separated (installed apps are added).
        #[arg(long, value_delimiter = ',')]
        lexicon: Vec<String>,
        /// Read speech from these WAV files instead of the microphone (testing).
        #[arg(long)]
        wav: Vec<PathBuf>,
    },
    /// List the tools the planner is offered.
    Tools,
    /// Print the OS terms section of the system prompt and, with --lookup, the extra lines
    /// a request would get.
    OsTerms {
        /// A request to look terms up for.
        #[arg(long)]
        lookup: Option<String>,
    },
    /// Measure the core's own overhead (fast path, schema validation).
    Bench {
        /// Passes over the phrase corpus.
        #[arg(long, default_value_t = 2000)]
        iterations: usize,
    },
    /// Inspect or clear the long-horizon history diary (works even when `[history]` is off, so a
    /// diary written earlier can still be wiped).
    History {
        #[command(subcommand)]
        action: HistoryCmd,
    },
    /// Serve the mock executor over stdio (used by tests and demos).
    #[cfg(feature = "mock")]
    #[command(hide = true)]
    MockExec,
}

#[derive(Subcommand)]
enum HistoryCmd {
    /// Rows stored and where the file is.
    Stats,
    /// Delete the whole diary.
    Clear,
    /// Delete what has outlived its retention.
    Prune,
    /// Forget the last N minutes.
    ForgetLast {
        /// Minutes to forget.
        minutes: u32,
    },
}

fn history_cmd(cfg: &Config, action: &HistoryCmd) -> Result<()> {
    let path = cfg.history_file();
    if !path.exists() {
        println!("no history file at {}", path.display());
        return Ok(());
    }
    let mut h = nf_history::History::open(&cfg.history, &path)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match action {
        HistoryCmd::Stats => {
            let (events, episodes) = h.store().counts()?;
            println!(
                "{}: {events} events, {episodes} episodes (history is {})",
                path.display(),
                if cfg.history.enabled { "on" } else { "off" }
            );
        }
        HistoryCmd::Clear => {
            h.clear()?;
            println!("history cleared");
        }
        HistoryCmd::Prune => {
            let (e, p) = h.prune(now)?;
            println!("removed {e} events and {p} episodes");
        }
        HistoryCmd::ForgetLast { minutes } => {
            let n = h.forget_last(now, i64::from(*minutes) * 60)?;
            println!("removed {n} rows");
        }
    }
    Ok(())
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
    if let Some(b) = cli.os_knowledge {
        cfg.planner.os_knowledge = b;
    }
    if cli.no_fastpath {
        cfg.fastpath.enabled = false;
    }
    if cli.machine {
        cfg.context.machine = true;
    }
    if cli.ref_fast {
        cfg.context.ref_fast = true;
    }
    if cli.hide_unlisted {
        cfg.context.hide_unlisted = true;
    }
    if cli.no_memory {
        cfg.context.memory.enabled = false;
    }
    cfg.validate()?;
    Ok(cfg)
}

async fn build_agent(cli: &Cli, cfg: Config) -> Result<Agent> {
    let platform = match cli.platform.as_deref() {
        None => Platform::current(),
        Some(p) if cli.mock => {
            Platform::parse(p).ok_or_else(|| anyhow::anyhow!("unknown platform {p:?}"))?
        }
        Some(_) => return Err(anyhow::anyhow!("--platform needs --mock")),
    };
    let confirmer: Arc<dyn Confirmer> = if cli.yes {
        Arc::new(FixedConfirmer(Answer::Yes))
    } else {
        Arc::new(StdinConfirmer)
    };
    let mut installed_override = None;
    let mut previous_installed = None;
    let executor = if cli.mock {
        #[cfg(feature = "mock")]
        {
            match &cli.mock_state {
                Some(p) => {
                    let text = std::fs::read_to_string(p)?;
                    let v: serde_json::Value = serde_json::from_str(&text)?;
                    let st: nf_testkit::MockState = serde_json::from_value(v.clone())?;
                    installed_override = st.installed.clone();
                    previous_installed = v
                        .get("previous_installed")
                        .and_then(|x| serde_json::from_value(x.clone()).ok());
                    ExecutorChoice::Mock(nf_testkit::MockExecutor::from_state(st))
                }
                None => ExecutorChoice::Mock(nf_testkit::MockExecutor::new()),
            }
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
            installed_override,
            previous_installed,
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
        #[cfg(feature = "mock")]
        println!("{}", nightfoll_agent::run_context_bench(*iterations).await?);
        #[cfg(not(feature = "mock"))]
        println!("{}", nightfoll_agent::run_context_cpu(*iterations));
        return Ok(());
    }
    if let Command::OsTerms { lookup } = &cli.command {
        let platform = match cli.platform.as_deref() {
            Some(p) => {
                Platform::parse(p).ok_or_else(|| anyhow::anyhow!("unknown platform {p:?}"))?
            }
            None => Platform::current(),
        };
        let t = nf_osterms::OsTerms::embedded(platform);
        match lookup {
            Some(r) => println!("{}", t.lookup(r, 900).unwrap_or_default()),
            None => println!("{}", t.core_block()),
        }
        return Ok(());
    }
    let cfg = load_config(&cli)?;
    if let Command::History { action } = &cli.command {
        return history_cmd(&cfg, action);
    }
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
    let floor_cfg = cfg.safety.floor.clone();
    let agent = build_agent(&cli, cfg).await?;
    // Until the app shows a status line, a skill's countdown goes to stderr.
    agent.set_status_hook(Arc::new(|line| eprintln!("status: {line}")));
    // Physical-input yield and the double-Escape abort read passive OS counters (no event tap, no
    // permission) and are off by default. Never installed with the mock executor.
    let _abort_watch = if cli.mock {
        None
    } else {
        install_input_guard(&agent, &floor_cfg)
    };
    let result = dispatch(&cli, &agent).await;
    agent.shutdown().await;
    let code = result?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

fn install_input_guard(
    agent: &Agent,
    floor: &nf_config::FloorConfig,
) -> Option<nf_safety::AbortWatch> {
    if !floor.enabled || !(floor.input_yield.enabled || floor.emergency_abort.enabled) {
        return None;
    }
    let Some(source) = nf_input::system_source() else {
        eprintln!(
            "safety floor: no physical-input source on this platform, yield and abort are off"
        );
        return None;
    };
    let tracker = agent.input_tracker();
    tracker.set_source(source);
    if !floor.emergency_abort.enabled {
        return None;
    }
    let w = nf_safety::spawn_abort_watch(
        tracker,
        agent.cancel_hub(),
        std::time::Duration::from_millis(floor.emergency_abort.window_ms),
        std::time::Duration::from_millis(25),
    );
    if w.is_none() {
        eprintln!("safety floor: the input source cannot report key state, double Escape is off");
    }
    w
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
        Command::OsTerms { .. } => {}
        Command::Tools => {
            for n in agent.planner().tools().names() {
                println!("{n}");
            }
        }
        #[cfg(feature = "voice")]
        Command::Listen {
            models,
            stt_model,
            stt_url,
            lexicon,
            wav,
        } => {
            voice::listen(
                agent,
                models,
                stt_model,
                stt_url.as_deref(),
                lexicon,
                wav,
                cli.json,
            )
            .await?;
        }
        Command::Bench { .. } | Command::History { .. } => {}
        #[cfg(feature = "mock")]
        Command::MockExec => {}
    }
    Ok(code)
}

#[cfg(feature = "voice")]
mod voice {
    //! Microphone -> VAD -> end of turn -> Parakeet -> agent, one request per final transcript.

    use super::print_report;
    use anyhow::{anyhow, Context, Result};
    use nf_core_types::Transcript;
    use nf_voice::audio::MicCapture;
    use nf_voice::{Lexicon, Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine};
    use nightfoll_agent::Agent;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn expand_home(p: &str) -> PathBuf {
        match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
            _ => PathBuf::from(p),
        }
    }

    /// Display names of the apps in /Applications, /System/Applications and ~/Applications.
    fn installed_app_names() -> Vec<String> {
        let mut dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        if let Some(h) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(h).join("Applications"));
        }
        let mut out = Vec::new();
        for d in dirs {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(stem) = name.strip_suffix(".app") {
                    out.push(stem.to_string());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    pub async fn listen(
        agent: &Agent,
        models: &str,
        stt_model: &str,
        stt_url: Option<&str>,
        extra: &[String],
        wavs: &[PathBuf],
        json: bool,
    ) -> Result<()> {
        let paths = ModelPaths::with_model(expand_home(models), stt_model);
        paths
            .check()
            .map_err(|e| anyhow!("speech models not found: {e}"))?;
        let mut cfg = VoiceConfig::new(paths);
        cfg.mode = Mode::Auto;
        cfg.partial_interval_ms = 0;
        let mut names = installed_app_names();
        names.extend(extra.iter().filter(|s| !s.trim().is_empty()).cloned());
        let (engine, engine_name) = match stt_url {
            Some(url) => {
                let backend = nf_voice::stt::HttpBackend::new(url)
                    .map_err(|e| anyhow!("cannot reach the STT server: {e}"))?;
                (
                    VoiceEngine::with_backend(cfg, Arc::new(backend)),
                    format!("STT server {url}"),
                )
            }
            None => (
                VoiceEngine::new(cfg).map_err(|e| anyhow!("cannot load speech models: {e}"))?,
                format!("local Parakeet {stt_model}"),
            ),
        };
        let engine = engine.with_lexicon(Lexicon::new(&names));
        let (session, mut stream) = engine
            .open()
            .map_err(|e| anyhow!("cannot open voice session: {e}"))?;
        let session = Arc::new(session);
        let mut mic = None;
        if wavs.is_empty() {
            let (tx, rx) = std::sync::mpsc::channel();
            let m = MicCapture::start(tx)
                .map_err(|e| anyhow!("{e}"))
                .context("cannot open the microphone (allow it for this terminal in System Settings, Privacy and Security, Microphone)")?;
            eprintln!(
                "listening on {} ({engine_name}, {} lexicon names). Speak a request; Ctrl-C quits.",
                m.device_name,
                names.len()
            );
            mic = Some(m);
            let feeder = session.clone();
            std::thread::spawn(move || {
                for chunk in rx {
                    if feeder.feed(&chunk).is_err() {
                        break;
                    }
                }
            });
        } else {
            let mut audio = Vec::new();
            for w in wavs {
                audio.extend(
                    nf_voice::audio::load_wav_16k(w)
                        .map_err(|e| anyhow!("cannot read {}: {e}", w.display()))?,
                );
                // Trailing silence so the turn detector closes each utterance.
                audio.extend(std::iter::repeat_n(
                    0.0f32,
                    nf_voice::SAMPLE_RATE as usize * 3 / 2,
                ));
            }
            eprintln!(
                "reading {} WAV file(s) ({} lexicon names)",
                wavs.len(),
                names.len()
            );
            // The feeder owns the only handle: dropping it at the end flushes the last
            // turn and ends the transcript stream.
            let feeder = session;
            std::thread::spawn(move || {
                for chunk in audio.chunks(1600) {
                    if feeder.feed(chunk).is_err() {
                        return;
                    }
                }
                drop(feeder);
            });
        }
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => break,
                t = stream.next() => {
                    let Some(t) = t else { break };
                    let text = t.text.trim();
                    if !t.is_final || text.is_empty() {
                        continue;
                    }
                    eprintln!("heard: \"{text}\" (speech end to text {} ms)", t.endpoint_wait_ms + t.latency_ms);
                    let req = Transcript {
                        text: text.to_string(),
                        confidence: t.confidence,
                        stt_latency_ms: Some(t.endpoint_wait_ms + t.latency_ms),
                        words: t
                            .words
                            .iter()
                            .map(|w| nf_core_types::WordTiming {
                                word: w.word.clone(),
                                start_ms: w.start_ms,
                                end_ms: w.end_ms,
                            })
                            .collect(),
                    };
                    print_report(&agent.handle(req).await, json);
                }
            }
        }
        drop(mic);
        Ok(())
    }
}
