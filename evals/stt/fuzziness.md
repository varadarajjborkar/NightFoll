# STT vocabulary correction: fuzziness curve

Date 2026-12-20. `nf-vocab` corrector with the demo scene vocabulary (`demo_vocab.tsv`: the apps installed on the user's Mac, the apps running in the demo, what the YouTube page shows, two chats). Parakeet and Bark transcripts are not re-run here: the inputs are what the recognizer already said.

Inputs:
- `demo_errors.tsv`: hand-labelled mishearings. 15 come from the demo logs in `~/nightfoll-data/demo` ("shots" for "shorts", "VS Xcode" for "VS Code", "Comment browser" for "Comet browser", "Arian Bains", "Varadharaj Burkar"), 17 are synthetic confusions of the same kinds (WhatsApp, Chess, Firefox, Safari, Terminal, Discord, Google Chrome).
- `clean_commands.txt`: 63 correct commands that must not change (words that sound like names: "comment", "take a shot", "a short video", "the main door", "open vscode"), committed.
- Every other distinct `heard:` line of the demo logs (251) counts as a correct line. A change there is a false correction unless the labels missed a real error; the listings below show which.

32 labelled mishearings (15 demo, 17 synthetic), 314 correct lines (63 synthetic, 251 demo), 81 vocabulary terms

Reproduce (the log part needs `~/nightfoll-data/demo`; without `--logs` it runs on the committed files only):

```
cd agent && cargo run -p nf-vocab --release --example fuzz_curve -- \
  --errors ../evals/stt/demo_errors.tsv --vocab ../evals/stt/demo_vocab.tsv \
  --clean ../evals/stt/clean_commands.txt --logs ~/nightfoll-data/demo --list 0.6,0.8,1.0
```

`cargo test -p nf-vocab --test eval` runs the committed part at the default and fails on any false correction or unfixed demo error.

## Curve

"fixed" counts lines whose corrected text equals the intended text (case and punctuation ignored); "wrong fix" is a line that changed into something other than the intended text; "missed" stayed as heard.

| fuzziness | fixed | fixed demo | wrong fix | missed | false corrections (synthetic) | false corrections (demo) |
|---|---|---|---|---|---|---|
| 0.00 | 1/32 | 0/15 | 0 | 31 | 0/63 | 0/251 |
| 0.05 | 14/32 | 5/15 | 0 | 18 | 0/63 | 0/251 |
| 0.10 | 18/32 | 8/15 | 0 | 14 | 0/63 | 0/251 |
| 0.15 | 18/32 | 8/15 | 0 | 14 | 0/63 | 0/251 |
| 0.20 | 18/32 | 8/15 | 0 | 14 | 0/63 | 0/251 |
| 0.25 | 20/32 | 10/15 | 0 | 12 | 0/63 | 0/251 |
| 0.30 | 20/32 | 10/15 | 0 | 12 | 0/63 | 0/251 |
| 0.35 | 20/32 | 10/15 | 0 | 12 | 0/63 | 0/251 |
| 0.40 | 21/32 | 10/15 | 0 | 11 | 0/63 | 0/251 |
| 0.45 | 25/32 | 14/15 | 0 | 7 | 0/63 | 0/251 |
| 0.50 | 25/32 | 14/15 | 0 | 7 | 0/63 | 0/251 |
| 0.55 | 25/32 | 14/15 | 0 | 7 | 0/63 | 0/251 |
| 0.60 | 27/32 | 15/15 | 0 | 5 | 0/63 | 0/251 |
| 0.65 | 28/32 | 15/15 | 0 | 4 | 1/63 | 0/251 |
| 0.70 | 28/32 | 15/15 | 0 | 4 | 1/63 | 0/251 |
| 0.75 | 28/32 | 15/15 | 0 | 4 | 1/63 | 1/251 |
| 0.80 | 28/32 | 15/15 | 0 | 4 | 1/63 | 1/251 |
| 0.85 | 29/32 | 15/15 | 0 | 3 | 1/63 | 2/251 |
| 0.90 | 29/32 | 15/15 | 0 | 3 | 1/63 | 6/251 |
| 0.95 | 27/32 | 13/15 | 2 | 3 | 4/63 | 7/251 |
| 1.00 | 27/32 | 13/15 | 2 | 3 | 4/63 | 7/251 |

## Reading it

- Fuzziness 0 changes nothing. From 0.45 the demo errors are fixed (14 of 15), at 0.60 all 15, with no false correction on the 314 correct lines.
- The default is **0.60**: the largest value before the first false correction (0.65 changes one synthetic line, 0.75 the first demo line). Above 0.9 ordinary words start to turn into app names ("main" to "Mail", "sorry" to "Siri", "previous page" to "Preview page"), and at 0.95 two fixes turn into wrong fixes.
- What 0.60 still misses: "Hearts app" for WhatsApp, "Chase" for Chess (an ordinary word, so it needs more evidence), "versus code" and "vs coat" for VS Code, "Firefocks" for Firefox. The recognizer prompt of the Whisper engine fixes "versus code" already; Parakeet hotwords are the follow-up.
- The vocabulary matters more than the knob: the same 15 demo errors are fixed only because the right name is in the scene (Comet running, Shorts visible, VS Code running or installed). With an empty or wrong scene nothing is corrected, which is the safe failure.
- Limits: the labels were written by one person after the demo, the scene is the same for every line (a stand-in for the real per-utterance snapshot), and the demo logs contain only 286 utterances. Re-measure with the saved audio of `[stt] save_audio`.
