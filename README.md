<div align="center">

<img src="docs/assets/logo.svg" alt="NightFoll logo" width="112">

# NightFoll

**Say it. Your computer does it.**

NightFoll is an open voice agent that controls your computer. It understands natural speech, reads the screen, and opens, clicks, types and scrolls on your behalf, powered by small open models running entirely on your own hardware.

[How it works](#how-it-works) · [Models](#models) · [Benchmarks](#benchmarks) · [Getting started](#getting-started) · [Architecture](docs/architecture.md)

![CI](https://github.com/varadarajjborkar/NightFoll/actions/workflows/ci.yml/badge.svg?branch=main)
![Rust](https://img.shields.io/badge/Rust-agent-B7410E?logo=rust&logoColor=white)
![Swift](https://img.shields.io/badge/Swift-macOS-F05138?logo=swift&logoColor=white)
![Python](https://img.shields.io/badge/Python-training-3776AB?logo=python&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-2FA866)

</div>

## Features

- **Natural speech.** Hesitations, corrections, half sentences and casual words are understood.
- **Hears you, not the video.** What the computer plays is taken out of the microphone, with or without headphones, and the sound itself is never changed (macOS).
- **Screen awareness.** Finds things by name, type, colour, number or position, in native apps and on the web: "the third folder in the sidebar", "the option just below that".
- **Multi-step tasks.** Plans, acts, checks the result and continues until the task is complete.
- **Follow-ups.** "Even more", "the second one" and "the one next to it" refer to what was just done.
- **Undo.** Remembers its own actions and can reverse them.
- **Its own cursor.** A small blinking character does the pointing, so your own pointer stays free.
- **Private by design.** Speech, screen content and models stay on your own network.

| You say | NightFoll |
| --- | --- |
| "Close the rightmost two tabs" | closes exactly those two |
| "Undo that" | restores both tabs |
| "Go to Appearance and switch to dark" | opens the page and changes the setting |
| "Search for emperor penguin, then open the talk page" | types, searches and clicks |
| "Reduce the sound by twenty percent", then "even more" | lowers the volume twice |
| "Right click on the second file" | opens its context menu |
| "Press seven plus eight equals" | presses each button of the calculator |
| "Open the video by National Geographic" | finds the one from that channel |
| "Open the fifth video" | counts on past the edge of the screen |

## How it works

```mermaid
flowchart LR
    YOU(["You speak"]):::you

    subgraph PC["Your computer"]
        direction LR
        HEAR["1 Hear<br/>speech to text"]:::hear
        THINK["2 Understand<br/>quick rules first"]:::think
        SAFE["4 Stay safe<br/>was it asked?"]:::safe
        ACT["5 Act<br/>click, type, scroll"]:::act
        CHECK["6 Check<br/>did it work?"]:::check
    end

    subgraph GPU["Your graphics card"]
        direction TB
        PLAN["Planner, 4B<br/>picks the next step"]:::model
        POINT["3 Look: grounder, 4B<br/>finds it on the screen"]:::model
    end

    YOU --> HEAR --> THINK --> SAFE --> ACT --> CHECK
    THINK <-- "harder requests" --> PLAN
    THINK <-- "where is it?" --> POINT
    CHECK -- "not done yet" --> THINK

    style PC fill:#faf7ff,stroke:#b879fc,color:#4c1d95
    style GPU fill:#f8fafc,stroke:#94a3b8,color:#334155
    classDef you fill:#b879fc,stroke:#7c3aed,color:#ffffff
    classDef hear fill:#fef3c7,stroke:#d97706,color:#78350f
    classDef think fill:#ede9fe,stroke:#7c3aed,color:#4c1d95
    classDef safe fill:#fee2e2,stroke:#dc2626,color:#7f1d1d
    classDef act fill:#dcfce7,stroke:#16a34a,color:#14532d
    classDef check fill:#e0f2fe,stroke:#0284c7,color:#0c4a6e
    classDef model fill:#e0e7ff,stroke:#3b5bdb,color:#1e2a78
```

1. **Hear.** What the computer itself plays is removed from the microphone signal, then speech is transcribed on the device.
2. **Understand.** A rule engine answers simple commands in milliseconds. Everything else goes to the *planner*, a 4B language model that chooses from about 60 typed tools such as `app_open` and `ui_click`.
3. **Look.** The accessibility tree describes the controls on the screen. When a control has no usable name, the *grounder*, a 4B vision model, locates it in a screenshot.
4. **Stay safe.** Deterministic checks run before every action: was it requested, is the target still the same, is the field a password box.
5. **Act.** A native executor performs the action on macOS, Windows or Android.
6. **Check.** The screen is read again, and the task continues if it is not complete.

The design principle: **models propose, code decides.** Small models are fast and private but not reliable enough on their own, so every action passes through logic that can be tested.

## Models

| Role | Model | Format | Latency |
| --- | --- | --- | --- |
| Speech recognition | [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) | Core ML on the Neural Engine, or int8 on the CPU | about 90 ms |
| Planner | [Underdog-Poodle-4B](https://huggingface.co/LoyalAI/Underdog-Poodle-4B) + [NightFoll Planner LoRA](https://huggingface.co/varadarajborkar/NightFoll-Planner-4B-LoRA) | Q4_K_M, 16k context | 2 to 3 s |
| Grounder | [Holo-3.1-4B](https://huggingface.co/Hcompany/Holo-3.1-4B) + [NightFoll Grounder LoRA](https://huggingface.co/varadarajborkar/NightFoll-Grounder-4B-LoRA) | Q4_K_M, 8k context | 1 to 2 s |

The planner and the grounder run side by side in under 8 GB of video memory.

## Benchmarks

**Planner:** exact match on tool and arguments

| Test set | Samples | Base model | NightFoll |
| --- | ---: | ---: | ---: |
| Held-out commands | 206 | 69.9% | **82.0%** |
| Held-out phrasing | 274 | 90.1% | **92.3%** |
| Pointer actions (drag, hold, hover) | 123 | 52.0% | **90.2%** |

**Grounder:** click inside the target

| Test set | Samples | Accuracy |
| --- | ---: | ---: |
| ScreenSpot-v2 | 1,272 | 93.9% |
| ScreenSpot-Pro | 1,581 | 49.4% |

Fine-tuning improves accuracy on macOS screens (76.7% to 88.3%). On the two public benchmarks above it performs on par with the base model or slightly below it.

**End to end:** task completed

| Test set | Tasks | Success |
| --- | ---: | ---: |
| Live macOS with real applications and websites | 315 | 91% |
| Conversational requests | 118 | 94% |
| Simulated desktop applications | 190 | 89% |
| Everyday requests with fillers and odd wording | 445 | 97% |
| Safety-critical requests | 16 | 100% |
| Held-out task types | 179 | 54% |

Measured on 26 December 2026, the live and the held-out set on 24 December. The live set was graded by hand from the run logs. All sets but the held-out one were used during development. The held-out set measures generalisation to unfamiliar tasks, where 19% of attempts ended in an incorrect action. Improving it is the main focus of current work. The evaluation code is in [evals](evals).

**Listening while a video plays:** commands understood word for word

| Situation | Commands | Without removal | NightFoll |
| --- | ---: | ---: | ---: |
| Loudspeaker, voice between 5 dB louder and 10 dB quieter than the video | 160 | 15% | **64%** |
| Loudspeaker, voice 5 dB louder | 40 | 25% | **85%** |
| Headphones that leak a little | 80 | 8% | **95%** |
| Headphones | 80 | **96%** | 95% |

Real loudspeaker recordings from 40 rooms ([AEC Challenge](https://github.com/microsoft/AEC-Challenge)) with recorded commands added. Half of the rooms were used to choose the settings; the other half gives 60%. Method and cost (under 1% of one processor core): [docs/research/echo.md](docs/research/echo.md).

## Requirements

- **Client:** Mac with Apple silicon, macOS 14 or later, 8 GB of RAM
- **Model host:** GPU with 8 GB of memory, on the same local network
- **Storage:** 7 GB for the models
- **Build tools:** [Rust](https://rustup.rs) and Xcode

Windows is supported with less test coverage. Android support is experimental.

## Getting started

```bash
git clone https://github.com/varadarajjborkar/NightFoll.git
cd NightFoll

# Build the macOS executor and the agent
(cd exec/mac && swift build -c release)
(cd agent && cargo build --release --features nightfoll-agent/voice)

# Create a configuration and set the address of your model host
mkdir -p ~/.config/nightfoll
cp agent/config.example.toml ~/.config/nightfoll/config.toml

# Verify permissions and connections
agent/target/release/nightfoll-agent check

# Start with text input, or with voice
agent/target/release/nightfoll-agent repl
agent/target/release/nightfoll-agent listen
```

**Permissions.** macOS asks for Accessibility, Screen & System Audio Recording and Microphone access. The `check` command reports anything that is missing.

**Model host.** Any server with an OpenAI-compatible API works. Scripts for [llama.cpp](https://github.com/ggml-org/llama.cpp) on Windows are in [server/laptop](server/laptop). The adapters are available for llama.cpp and PEFT.

## Project structure

| Path | Contents |
| --- | --- |
| [`agent/`](agent) | Core agent in Rust: speech, rules, planning, safety and verification |
| [`exec/`](exec) | Native executors for macOS (Swift), Windows and Android (Rust) |
| [`spec/`](spec) | Tool specification shared by all platforms |
| [`ml/`](ml) | Training data pipelines and LoRA training |
| [`evals/`](evals) | Benchmarks and evaluation tools |
| [`server/`](server) | Model serving |
| [`docs/`](docs) | Architecture and design documents |

## Development

```bash
(cd agent && cargo test --workspace)
(cd exec/mac && swift test)
```

The test suites need no models, microphone or network access.

## Safety and privacy

- All processing happens on your own devices. No account or cloud service is required.
- Purchases and emptying the Trash require confirmation.
- Password fields are never filled unless explicitly requested.
- Saying "stop" ends the current task.

NightFoll is experimental software. Supervise it, especially for actions that can not be undone.

## Limitations

- Accuracy drops on unfamiliar applications and layouts.
- Controls without accessible names are harder to find.
- Requests that need the planner take 2 to 5 seconds.
- Uncommon names may be misheard.
- Filling in a whole form from one sentence does not always place every value.

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and [CONTRIBUTOR_LICENSE.md](CONTRIBUTOR_LICENSE.md) for the contributor license agreement.

## License

NightFoll is released under the [MIT License](LICENSE). The following components keep their own licenses:

| Component | License |
| --- | --- |
| Planner base model and adapter | CC BY-NC 4.0, non-commercial |
| Grounder adapter | CC BY-NC-SA 4.0, non-commercial |
| `agent/crates/nf-fastpath/data/sites.tsv` (Tranco list) | CC BY-NC 4.0, non-commercial |
| `agent/crates/nf-fastpath/data/psl_icann.txt` (Public Suffix List) | MPL 2.0 |
| `agent/crates/nf-vocab/data/common_words_10k.txt` (wordfreq) | CC BY-SA 4.0 |
| `evals/stt/indian_en.jsonl` (Monsoon en-IN) | CC BY 4.0 |
| `evals/grounding_zoom/guirilla_test_clean.jsonl` (GUIrilla) | CC BY-NC 4.0, non-commercial |
