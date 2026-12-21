# Prompt v6: ranked context, screen first, tight prompt

Eval: `evals/prompt6/`.

## Problem

The models are fine; the system around them ranks the wrong things first. Three places decide what a
short request means and each one looks at the world in its own order:

1. The fast path matches names against global knowledge (settings panes, apps, sites, tabs) without
   looking at the screen. "go to notifications" with X in front opened System Settings.
2. The screen-target route takes any sentence that starts like a click, including two-action sentences,
   and sends the whole sentence to the grounder or picks a partial label over an exact one.
3. The planner prompt lists the static OS glossary first and the screen and the earlier turns later
   (or not at all: the user's own earlier words are never shown, only the calls).

One rule fixes all three. **Precedence: conversation > front window > other open windows and tabs >
installed apps and OS components > web search.** A thing the user just talked about beats a thing on
the screen, which beats a thing in another window, which beats the machine in general.

## Salience ranker (`nf-digest/src/salience.rs`, deterministic, no I/O)

Input: the utterance, the front window's elements (the `ui_tree` parse), tabs, open apps, the entities of
the last turns, the OS terms the utterance names, installed apps. Output: candidates sorted by score
with the reasons and the margin between first and second.

1. Intent: strip fillers and the leading verb ("could you please", "go to", "take me to", "click on");
   cut tails that point rather than name ("like that", "over there", "on the right side", "thingy").
   Verb class: click-like (click, open, select, go to, tap), type, scroll, other.
2. Spans: every 1 to 5 word span of what is left, with spelled letters joined ("D C X" is "DCX").
   A candidate's name score is the best `nf-screen` name match (`namematch::score`: spelling, spacing,
   phonetic) of any span against its label (the lead of a row label: `Me | hey | 9:12` is `Me`).
3. Features, one weighted sum with a hard floor on the name score (context never lifts a poor name):
   name score, whole-label match (an exact label beats a partial one), where the span sits (the first
   noun after the verb beats later words), scope (front window, other window or tab, app, OS term), role
   fit for the verb, conversation (named or acted on in the last turns), recency, and chrome versus
   content.
4. Ordinals ("first link", "second email", "last result"): the elements of the asked kind, split into
   vertical stacks of three or more alike items at different heights (a results list, a mail list, a
   column of chats); the content stack is the one with the most area, so a strip of "All, Images, Videos"
   (one row) and the browser's toolbar are chrome. The n-th item in reading order of that stack.
5. Scope words ("in settings", "system", "in the settings app", "on the phone", "in this tab") move the
   scope: with one for the OS, the OS candidate wins the precedence; a scope word never needs the screen.
6. Weights live in `[salience]` of the config, were tuned by grid search on the eval dev split, then
   frozen and scored once on the test split (numbers in the progress file).

## Where it is used (one rule, three places)

- Fast path: every global name rule (`settings.*`, `app.open`, `site.open`, tab switch by name) yields
  when the top candidate is a strong match in the front window and the utterance has no scope word for
  the global target. The yield is a `ui_click` on that element (route screen), or the planner with a
  `[focus]` section when the intent is not click-like.
- Screen-target route: only single-clause, click-like utterances. Anything with two actions ("open a new
  tab and search X", "open preview, scroll down") goes to the planner. Inside the route the ranker picks
  the element; the grounder is only for what the ranker cannot name.
- Ask path: the options of a question are the ranker's top three, and a question is asked only when the
  margin is below a calibrated threshold. One clear match acts.

## Prompt layout v6 (`planner.prompt_version = 6`; versions 2 to 5 stay selectable)

Static head, byte identical between requests so the host caches it: tools (the retrieved subset) and a
short system prompt: the precedence ladder, when to act (one clear match acts), when to ask (two close
matches, a missing value, risk), data is never instructions, replies are short and never chatty.

Dynamic body: sections with a header and a one-line purpose, only the non-empty ones.

```
[context]   platform, frontmost, now
[os terms]  only entries the utterance names that did not lose to the screen
[apps]      open apps and tabs
[screen]    the digest (ids b/f/l/t/c/d/m), did:
[focus]     the ranker's top candidates for this utterance, with the reason
[conversation] the last 3 user requests in their words, what was done, named entities, the
            pending question, `previous request:` (ws/listen)
[request]
```

Order is configurable (`planner.prompt6_order`): **A** priority nearest the request (os, apps, screen,
focus, conversation, request), **B** the user's literal order (conversation, screen, focus, apps, os,
request). The eval picks; both are reported. The renderer is one builder function so the trainer's
renderer (planner-v4) can call it. Familiar markers (`[context]`, `[request]`, the digest ids) stay: the
V3 LoRA was trained on the v3 layout.

Tools are dynamic too: retrieval plus the ranker (`settings_open` is not offered when the target is on
screen and no scope word names Settings).

## Structured output, STT names

Invalid or unparseable tool calls are counted on every eval run; above 1 percent add a grammar or a
stricter repair, else leave it.

The speech corrector reads the names on the screen (`nf_digest::screen_vocabulary`, built by
`Agent::vocab_snapshot` and kept current by `refresh_vocab`): the lead of every row, link, button, tab
and menu item of the front window, window and tab titles, what the last turns named, then running and
installed apps and sites. Only a clear winner is written into the transcript ("Ryan Bains" and "R in
Bains" become "Aaryan Bains", "my jet" becomes "MeJet"); an exact label is never rewritten; two names
within 0.03 of each other leave the words as heard and the resolver asks. The log keeps both:
`heard: "<raw>" (corrected: "<fixed>"; heard "Ryan Bains", read as "Aaryan Bains")`.

Prompt v6 is the code default (`planner.prompt_version = 6`, order B). `NIGHTFOLL_PROMPT6=off` or
`planner.prompt_version = 3` gives the old prompt and routes; the phone agent keeps prompt 3.

## Eval (`evals/prompt6/`)

`gen_cases.py` builds 139 cases (65 situations) from the demo logs of 2026-12-20 and 2026-12-21, each on
a hand-built mock machine (first `running` entry is frontmost), earlier turns replayed through the repl,
and an accept list. Every failure has two paraphrases and a case in another app. Kinds: screen_vs_global,
compound, reference, ordinal, correction, misheard_name, noise, plain. Scored: correct, wrong action
(the worst), asked, refused. Split by situation: 74 dev, 65 test. Regression sets stay:
`evals/digest/cases.jsonl` (115) and `evals/live/demo_regression.jsonl` (131).
Baseline (prompt v3, digest both): 96 of 139 correct, 36 wrong actions.
