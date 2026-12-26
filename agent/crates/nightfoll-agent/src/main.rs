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
    /// Use the in-process mock for the host's executor only (like `--mock`), and leave the phone
    /// executor real. For phone trials: the Mac is never touched, the phone is driven (or, with
    /// `NF_EXEC_DRY_RUN=1`, only read).
    #[arg(long, global = true)]
    mock_host: bool,
    /// Where requests go when they name no device: `host` (this computer) or `phone` (the Android
    /// phone over ADB; config `[devices] default`). "On my phone, ..." and "on my mac, ..." in the
    /// request always win.
    #[arg(long, global = true)]
    target: Option<String>,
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
    /// Listen on the microphone and run each spoken request (automatic end of turn; Ctrl-C
    /// quits). The engine comes from `[stt] engine` or `--stt`; every transcript is corrected
    /// against the vocabulary of the moment (windows, labels, running and installed apps).
    /// Built with `--features voice`.
    #[cfg(feature = "voice")]
    Listen {
        /// Speech models directory holding the Parakeet folder and silero_vad.onnx
        /// (default: `[stt] models_dir`, else `~/nightfoll-data/voice/models`).
        #[arg(long)]
        models: Option<String>,
        /// Parakeet model folder inside `models` (default: `[stt] parakeet_model`).
        #[arg(long)]
        stt_model: Option<String>,
        /// How readily a heard word is replaced by a vocabulary name: 0 off to 1 aggressive
        /// (default: `[stt] fuzziness`).
        #[arg(long)]
        fuzziness: Option<f64>,
        /// Save every utterance as a WAV (and a text file) in `~/nightfoll-data/voice/utterances`
        /// (also `[stt] save_audio = true`).
        #[arg(long)]
        save_audio: bool,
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
    if let Some(t) = &cli.target {
        match nf_core_types::DeviceTarget::parse(t) {
            Some(nf_core_types::DeviceTarget::Phone) => cfg.devices.default = "phone".into(),
            Some(nf_core_types::DeviceTarget::Host) => cfg.devices.default = "host".into(),
            None => return Err(anyhow::anyhow!("--target must be host or phone, not {t:?}")),
        }
    }
    if cli.mock && !cfg.devices.phone.args.iter().any(|a| a == "--mock") {
        // A mock run never reaches a real phone either: the phone executor serves its fake feed.
        cfg.devices.phone.args.push("--mock".into());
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

fn is_listen(c: &Command) -> bool {
    #[cfg(feature = "voice")]
    {
        matches!(c, Command::Listen { .. })
    }
    #[cfg(not(feature = "voice"))]
    {
        let _ = c;
        false
    }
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
    } else if is_listen(&cli.command) {
        // The user speaks and never types: questions are answered by voice.
        nightfoll_agent::VoiceConfirmer::global()
    } else {
        Arc::new(StdinConfirmer)
    };
    let mut installed_override = None;
    let mut previous_installed = None;
    let executor = if cli.mock || cli.mock_host {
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
    let mut agent = Agent::new(
        cfg,
        AgentOptions {
            platform,
            executor,
            confirmer,
            installed_override,
            previous_installed,
        },
    )
    .await?;
    // The model is asked whether anything was asked before it acts; NIGHTFOLL_ASK_GATE=0 is off.
    agent.set_answer_questions(std::env::var("NIGHTFOLL_ANSWER").map_or(true, |v| v != "0"));
    // A request goes on until the screen shows it; NIGHTFOLL_FINISH=0 stops after the first plan.
    agent.set_finish_requests(std::env::var("NIGHTFOLL_FINISH").map_or(true, |v| v != "0"));
    // Roundabout wording is restated by the model first; NIGHTFOLL_RESTATE=0 leaves it to rules.
    agent.set_restate(std::env::var("NIGHTFOLL_RESTATE").map_or(true, |v| v != "0"));
    // The tools every prompt begins with stay read on the server; NIGHTFOLL_WARM=0 is off.
    agent.set_warm(std::env::var("NIGHTFOLL_WARM").map_or(true, |v| v != "0"));
    // The last commands as a chat, under test: NIGHTFOLL_ROLLING=1 turns it on.
    agent.set_rolling_log(std::env::var("NIGHTFOLL_ROLLING").is_ok_and(|v| v == "1"));
    // Steps one look after a step may name beforehand, under test: NIGHTFOLL_AHEAD=2.
    agent.set_steps_ahead(
        std::env::var("NIGHTFOLL_AHEAD")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
            .min(3),
    );
    // The menu's command for a control that can not be pressed, under test: 1 turns it on.
    agent.set_by_the_menu(std::env::var("NIGHTFOLL_BY_MENU").is_ok_and(|v| v == "1"));
    // The list of the task in the look after each of its steps, under test: 1 turns it on.
    agent.set_checklist(std::env::var("NIGHTFOLL_CHECKLIST").is_ok_and(|v| v == "1"));
    // A long sentence over a form is one request with many parts; NIGHTFOLL_PARTS=0 is off.
    agent.set_parts(std::env::var("NIGHTFOLL_PARTS").map_or(true, |v| v != "0"));
    // One-letter questions, under test: shadow asks and writes down, on lets a sure answer count.
    let mode = |k: &str| {
        std::env::var(k).map_or(nightfoll_agent::LetterMode::Off, |v| {
            nightfoll_agent::LetterMode::named(&v)
        })
    };
    let number = |k: &str| std::env::var(k).ok().and_then(|v| v.parse().ok());
    let plain = nightfoll_agent::Letters::default();
    agent.set_letters(nightfoll_agent::Letters {
        // No look after an act that was all of the request; NIGHTFOLL_ENOUGH=0 always looks.
        enough: match std::env::var("NIGHTFOLL_ENOUGH") {
            Ok(v) => nightfoll_agent::LetterMode::named(&v),
            Err(_) => nightfoll_agent::LetterMode::On,
        },
        done: mode("NIGHTFOLL_LETTER_DONE"),
        pick: mode("NIGHTFOLL_LETTER_PICK"),
        sure_done: number("NIGHTFOLL_DONE_SURE").unwrap_or(plain.sure_done),
        sure: number("NIGHTFOLL_LETTER_SURE").unwrap_or(plain.sure),
    });
    // Lines of a page that speak to an assistant are no answers, under test: 1 turns it on.
    agent.set_screen_is_data(std::env::var("NIGHTFOLL_SCREEN_IS_DATA").is_ok_and(|v| v == "1"));
    agent.set_ask_gate(std::env::var("NIGHTFOLL_ASK_GATE").map_or(true, |v| v != "0"));
    Ok(agent)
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
    // One look at the sharp screen in place of the vote, under test: 1 turns it on.
    let mut cfg = cfg;
    cfg.pointer.sharp |= std::env::var("NIGHTFOLL_SHARP").is_ok_and(|v| v == "1");
    // The vote of three more looks: 0 of 113 unsure points settled in the saved records, 4 to 11 s
    // each. The user is asked at once; NIGHTFOLL_VOTE=1 brings it back.
    cfg.pointer.vote &= std::env::var("NIGHTFOLL_VOTE").is_ok_and(|v| v == "1");
    // A press looks at the window in front alone, sharp; NIGHTFOLL_WINDOW_LOOK=0 shows it all.
    cfg.pointer.window |= std::env::var("NIGHTFOLL_WINDOW_LOOK").map_or(true, |v| v != "0");
    // Text read off the screen beside the pointing model; NIGHTFOLL_READ_SCREEN=0 is off.
    cfg.pointer.read |= std::env::var("NIGHTFOLL_READ_SCREEN").map_or(true, |v| v != "0");
    // The words of a pointing request before, after or on both sides of the picture, under test.
    if let Some(w) = std::env::var("NIGHTFOLL_WORDS")
        .ok()
        .and_then(|v| nf_config::WordsPlace::named(&v))
    {
        cfg.grounder.words = w;
    }
    let agent = build_agent(&cli, cfg).await?;
    // Until the app shows a status line, a skill's countdown goes to stderr.
    agent.set_status_hook(Arc::new(|line| eprintln!("status: {line}")));
    // Physical-input yield and the double-Escape abort read passive OS counters (no event tap, no
    // permission) and are off by default. Never installed with the mock executor.
    let _abort_watch = if cli.mock || cli.mock_host {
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
                    _ => {
                        let rep = agent.handle_safely(Transcript::from_text(t.text)).await;
                        print_report(&rep, cli.json);
                        if let Some(kept) = agent.record_run(&rep) {
                            let _ = kept.await;
                        }
                    }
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
            fuzziness,
            save_audio,
            lexicon,
            wav,
        } => {
            let opts = voice::ListenOptions {
                models: models.as_deref(),
                stt_model: stt_model.as_deref(),
                fuzziness: *fuzziness,
                save_audio: *save_audio,
                extra: lexicon,
                wavs: wav,
            };
            voice::listen(agent, &opts, cli.json).await?;
        }
        Command::Bench { .. } | Command::History { .. } => {}
        #[cfg(feature = "mock")]
        Command::MockExec => {}
    }
    Ok(code)
}

#[cfg(feature = "voice")]
mod voice {
    //! Microphone -> VAD -> end of turn -> recognizer -> vocabulary correction -> agent, one
    //! request per final transcript.

    use super::print_report;
    use anyhow::{anyhow, Context, Result};
    use nf_core_types::{Platform, Transcript};
    use nf_vocab::{Corrector, CorrectorConfig, SharedVocab, Source};
    use nf_voice::audio::MicCapture;
    use nf_voice::{Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine};
    use nightfoll_agent::Agent;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    /// What `listen` was asked for on the command line.
    pub struct ListenOptions<'a> {
        pub models: Option<&'a str>,
        pub stt_model: Option<&'a str>,
        pub fuzziness: Option<f64>,
        pub save_audio: bool,
        pub extra: &'a [String],
        pub wavs: &'a [PathBuf],
    }

    fn expand_home(p: &str) -> PathBuf {
        match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
            _ => PathBuf::from(p),
        }
    }

    /// The `heard:` line: the raw text, and the corrected text when a correction applied.
    /// Speech end to final transcript, in milliseconds.
    fn final_ms(t: &nf_voice::Transcript) -> u64 {
        t.endpoint_wait_ms + t.latency_ms
    }

    /// The agent request for a final voice transcript (corrected text, timings, confidence).
    fn request(t: &nf_voice::Transcript) -> Transcript {
        Transcript {
            text: t.text.trim().to_string(),
            confidence: t.confidence,
            stt_latency_ms: Some(final_ms(t)),
            words: t
                .words
                .iter()
                .map(|w| nf_core_types::WordTiming {
                    word: w.word.clone(),
                    start_ms: w.start_ms,
                    end_ms: w.end_ms,
                })
                .collect(),
        }
    }

    /// The line for a transcript in a script the configured language does not use.
    pub fn unreadable_line(raw: &str) -> String {
        format!(
            "heard: \"{}\" (not in the configured language, so I did not act: please say it again)",
            raw.trim()
        )
    }

    pub fn heard_line(raw: &str, text: &str, ms: u64, changes: &[nf_vocab::Correction]) -> String {
        if !raw.is_empty() && raw.trim() != text {
            // Which words were read as which name, so a wrong rewrite can be found in the log.
            let why: String = changes
                .iter()
                .map(|c| format!("; heard \"{}\", read as \"{}\"", c.from, c.to))
                .collect();
            format!(
                "heard: \"{}\" (corrected: \"{text}\"{why}) (speech end to text {ms} ms)",
                raw.trim()
            )
        } else {
            format!("heard: \"{text}\" (speech end to text {ms} ms)")
        }
    }

    /// Whether speech goes to the Neural Engine when its folder is installed.
    fn npu_wanted() -> bool {
        cfg!(target_os = "macos") && !std::env::var("NIGHTFOLL_STT_NPU").is_ok_and(|v| v == "0")
    }

    /// Parakeet on the Neural Engine where its folder is installed, else on the processor.
    /// `NIGHTFOLL_STT_NPU=0` keeps it on the processor.
    fn parakeet(
        cfg: VoiceConfig,
        models_dir: &std::path::Path,
        model: &str,
    ) -> Result<(VoiceEngine, String)> {
        use nf_voice::npu::NpuRecognizer;
        if let Some((program, folder)) = NpuRecognizer::find(models_dir).filter(|_| npu_wanted()) {
            match NpuRecognizer::new(&cfg, &program, &folder) {
                Ok(r) => {
                    return Ok((
                        VoiceEngine::with_backend(cfg, Arc::new(r)),
                        "local Parakeet v3 on the Neural Engine".into(),
                    ))
                }
                Err(e) => eprintln!("speech stays on the processor: {e}"),
            }
        }
        Ok((
            VoiceEngine::new(cfg).map_err(|e| anyhow!("cannot load speech models: {e}"))?,
            format!("local Parakeet {model}"),
        ))
    }

    /// The program that hands over a copy of what the Mac plays; it ends with this.
    struct MacSound {
        sound: Arc<nf_voice::machine::MachineSound>,
        child: std::process::Child,
    }

    impl Drop for MacSound {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// Start it. Without it (another system, no permission, `NIGHTFOLL_MAC_SOUND=0`) everything
    /// that is heard counts, as before.
    fn mac_sound(program: &std::path::Path) -> Option<MacSound> {
        if !cfg!(target_os = "macos")
            || std::env::var("NIGHTFOLL_MAC_SOUND").is_ok_and(|v| v == "0")
        {
            return None;
        }
        let mut child = std::process::Command::new(program)
            .arg("--mac-sound")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        let out = child.stdout.take()?;
        let sound = Arc::new(nf_voice::machine::MachineSound::default());
        let to = sound.clone();
        std::thread::spawn(move || to.follow(std::io::BufReader::new(out)));
        Some(MacSound { sound, child })
    }

    pub async fn listen(agent: &Agent, o: &ListenOptions<'_>, json: bool) -> Result<()> {
        let stt = agent.config().stt.clone();
        let models_dir = o.models.map_or_else(|| stt.models_path(), expand_home);
        let stt_model = o.stt_model.unwrap_or(&stt.parakeet_model).to_string();
        let paths = ModelPaths::with_model(&models_dir, &stt_model);
        let own_model = npu_wanted() && nf_voice::npu::NpuRecognizer::find(&models_dir).is_some();
        if own_model {
            paths.check_ears()
        } else {
            paths.check()
        }
        .map_err(|e| anyhow!("speech models not found: {e}"))?;
        let mut cfg = VoiceConfig::new(paths);
        cfg.language = stt.language.clone();
        cfg.mode = Mode::Auto;
        cfg.partial_interval_ms = 0;
        if o.save_audio || stt.save_audio {
            cfg.save_audio_dir = Some(stt.audio_dir());
        }
        let saving = cfg.save_audio_dir.clone();
        // Parakeet is the only engine; another one comes back behind `nf_voice::stt::SttBackend`.
        let (engine, engine_name) = parakeet(cfg, &models_dir, &stt_model)?;

        // The vocabulary of the moment: refreshed from the agent, read at each utterance.
        agent.refresh_vocab().await;
        let shared = Arc::new(SharedVocab::new());
        let extra: Vec<String> = o
            .extra
            .iter()
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .collect();
        let publish = |a: &Agent| {
            let mut v = a.vocab_snapshot();
            v.extend(&extra, Source::Running);
            shared.set(v);
        };
        publish(agent);
        let fuzziness = o.fuzziness.unwrap_or(stt.fuzziness).clamp(0.0, 1.0);
        let corrector = Corrector::new(CorrectorConfig {
            fuzziness,
            boosts: stt.corrector_values(),
            ..CorrectorConfig::default()
        });
        let engine = engine.with_vocab(shared.clone(), corrector, stt.prompt_tokens, 50);
        let n_terms = shared.get().len();
        // What the Mac plays is no request. A copy of it is read beside the microphone.
        let copy = o
            .wavs
            .is_empty()
            .then(|| mac_sound(&agent.config().executor_path(Platform::MacOs)))
            .flatten();
        let engine = match &copy {
            Some(c) => engine.with_machine_sound(c.sound.clone()),
            None => engine,
        };

        let (session, mut stream) = engine
            .open()
            .map_err(|e| anyhow!("cannot open voice session: {e}"))?;
        let session = Arc::new(session);
        let mut mic = None;
        let save_note = saving
            .as_ref()
            .map(|d| format!(", saving audio to {}", d.display()))
            .unwrap_or_default();
        if o.wavs.is_empty() {
            let (tx, rx) = std::sync::mpsc::channel();
            let m = MicCapture::start(tx)
                .map_err(|e| anyhow!("{e}"))
                .context("cannot open the microphone (allow it for this terminal in System Settings, Privacy and Security, Microphone)")?;
            eprintln!(
                "listening on {} ({engine_name}, {n_terms} vocabulary terms, fuzziness {fuzziness:.2}{save_note}). Speak a request; Ctrl-C quits.",
                m.device_name,
            );
            mic = Some(m);
            let feeder = session.clone();
            // What the Mac plays is taken out before anything listens for speech.
            let mut clean = copy
                .as_ref()
                .map(|c| nf_voice::echo::WithoutEcho::new(c.sound.clone()));
            std::thread::spawn(move || {
                for (chunk, at) in rx {
                    let fed = match clean.as_mut() {
                        Some(c) => {
                            let (ears, words) = c.push(&chunk, at);
                            feeder.feed_two(&ears, &words)
                        }
                        None => feeder.feed(&chunk),
                    };
                    if fed.is_err() {
                        break;
                    }
                }
            });
        } else {
            let mut audio = Vec::new();
            for w in o.wavs {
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
                "reading {} WAV file(s) ({engine_name}, {n_terms} vocabulary terms, fuzziness {fuzziness:.2}{save_note})",
                o.wavs.len(),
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
        let refresh = Duration::from_millis(stt.vocab_refresh_ms);
        let live = !o.wavs.is_empty() || stt.vocab_refresh_ms == 0;
        let mut tick = tokio::time::interval(if refresh.is_zero() {
            Duration::from_secs(3600)
        } else {
            refresh
        });
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut seq = 0u64;
        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => break,
                _ = tick.tick(), if !live => {
                    agent.refresh_vocab().await;
                    publish(agent);
                }
                t = stream.next() => {
                    let Some(t) = t else { break };
                    let text = t.text.trim();
                    if t.is_final && text.is_empty() && !t.raw_text.trim().is_empty() {
                        // The recogniser answered in a script that cannot be read (see
                        // `nf_voice::script`): nothing to act on, so ask for it again.
                        eprintln!("{}", unreadable_line(&t.raw_text));
                    }
                    if t.ended {
                        agent.show_busy(true).await;
                    }
                    if !t.is_final || text.is_empty() {
                        // nothing was made out: stop showing that it is being worked on
                        if t.is_final {
                            agent.show_busy(false).await;
                        }
                        continue;
                    }
                    eprintln!("{}", heard_line(&t.raw_text, text, final_ms(&t), &t.corrections));
                    // A question the agent asked is answered by the next thing said, so the
                    // loop keeps listening while a request waits; anything else said then is
                    // handled right after.
                    let confirm = nightfoll_agent::VoiceConfirmer::global();
                    // Each utterance has a number; the log says which one a result belongs to.
                    seq += 1;
                    let mut queue =
                        std::collections::VecDeque::from([(seq, request(&t))]);
                    // What ran in this turn and whether it succeeded, for the one "already
                    // satisfied" skip.
                    let mut done: Vec<nightfoll_agent::Ran> = Vec::new();
                    while let Some((n, req)) = queue.pop_front() {
                        if let Some(why) = nightfoll_agent::drop_reason(&req.text, &done) {
                            eprintln!("skipped queued utterance #{n} \"{}\": {why}", req.text);
                            continue;
                        }
                        let said = req.text.clone();
                        {
                            agent.show_busy(true).await;
                            let fut = agent.handle_safely(req);
                            tokio::pin!(fut);
                            // the stream can end (last WAV) while a request still runs
                            let mut ended = false;
                            let rep = loop {
                                tokio::select! {
                                    r = &mut fut => break r,
                                    t = stream.next(), if !ended => {
                                        let Some(t) = t else {
                                            ended = true;
                                            continue;
                                        };
                                        let said = t.text.trim();
                                        if !t.is_final || said.is_empty() {
                                            continue;
                                        }
                                        eprintln!("{}", heard_line(&t.raw_text, said, final_ms(&t), &t.corrections));
                                        if !confirm.hear(said) {
                                            // A task in hand takes a stop, a correction or a new
                                            // request (queued, with a line that says so).
                                            if let Some(line) = agent.hear_during_task(said) {
                                                eprintln!("{line}");
                                                continue;
                                            }
                                            seq += 1;
                                            queue.push_back((seq, request(&t)));
                                        }
                                    }
                                }
                            };
                            eprintln!("result for utterance #{n} \"{said}\":");
                            agent.show_busy(false).await;
                            print_report(&rep, json);
                            let _ = agent.record_run(&rep);
                            // What was heard while a task ran runs now, one at a time, in order.
                            for q in agent.take_queued() {
                                seq += 1;
                                queue.push_back((seq, Transcript::from_text(q)));
                            }
                            done.push(nightfoll_agent::Ran {
                                text: said.clone(),
                                succeeded: rep.went_through(),
                            });
                        }
                        // What the request did (a new window, another app) changes the next one.
                        publish(agent);
                    }
                }
            }
        }
        drop(mic);
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn an_unreadable_script_asks_to_say_it_again() {
            let l = unreadable_line("プレビューを開いて");
            assert!(
                l.contains("say it again") && l.contains("プレビュー"),
                "{l}"
            );
        }

        #[test]
        fn heard_line_shows_the_correction_only_when_there_is_one() {
            let change = nf_vocab::Correction {
                from: "comment browser".into(),
                to: "Comet browser".into(),
                source: nf_vocab::Source::Running,
                score: 0.9,
            };
            assert_eq!(
                heard_line("open the comment browser", "open the Comet browser", 300, &[change]),
                "heard: \"open the comment browser\" (corrected: \"open the Comet browser\"; heard \"comment browser\", read as \"Comet browser\") (speech end to text 300 ms)"
            );
            assert_eq!(
                heard_line("open Safari", "open Safari", 120, &[]),
                "heard: \"open Safari\" (speech end to text 120 ms)"
            );
            assert_eq!(
                heard_line("", "hi", 5, &[]),
                "heard: \"hi\" (speech end to text 5 ms)"
            );
        }
    }
}
