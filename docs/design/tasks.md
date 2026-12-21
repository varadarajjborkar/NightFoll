# Multi-step tasks

Goal (the user's words): reliable tasks of 3 to 8 steps that never get lost. Slow is fine, lost is
not. Every step verified, a plain final report, and when stuck it stops and says exactly where.

## Shape

```
utterance --split--> steps --ledger--> runner --per step--> doer (planner pipeline) --> screen read
                                          |                      ^
                                          +-- replan once -------+   stop and report on the second miss
```

- `nf-chains/src/task/split.rs`: cuts the request into at most 8 steps. Quoted text is one piece; a
  short step after a step ("save", "close") counts; "X after opening Y" is put in the order it
  happens; text that holds a verb after a plain "and" stays text ("type call mom and send flowers").
  Independent steps ("quit Slack and close Notes") do not become a task: the planner takes them as
  one plan, as before.
- `task/steps.rs`: the kind of a step: open, type content, write a collected value, save, close,
  read, search, select, message, send, play, hold. The kind picks the exact check.
- `task/ledger.rs`: goal, steps with status and one line of evidence, collected values with their
  source, the step budget. `Ledger::block()` is the compact `task:` block the planner sees (goal,
  done steps with evidence, the step in hand, the next one, the last value read); the v6 prompt puts it
  in its own `[task]` section last, next to `[request]`. Nothing else in the prompt grows.
- `task/run.rs`: for each step: read the screen, let the doer plan and act, wait, read again, judge
  with the exact postcondition of the kind. Unread is `unknown`, which stops the task; only a step
  that has no screen fact at all (a media key) ends `unchecked` and is said so.
- `task/read.rs`: a read step takes text from the accessibility tree of the front window (prices,
  an address, a title) and keeps it with its source (app, window, address). A page with no text is not
  guessed at: the step fails and says the page could not be read.
- `task/during.rs`: speech while a task runs. A stop word cancels it, a correction amends the step
  in hand or a later one of the same kind, anything else is queued with a spoken line. One
  foreground, one cursor: queued requests run only after the task.

## Rules the runner keeps

- A step is done when the screen shows its own effect: front app, field holds the text, the save
  sheet closed and the title has no edited mark, the window gone, the chat header is the contact
  (matched by name or by sound), the bubble is present, a results list for the query, the opened item
  is the one that was clicked, media is playing.
- One replan with the failure in the prompt, only when it is safe: never after a message that may
  be out (unless the screen shows it is not there), never after a click or typing that changed the
  screen and missed (a second click on a new screen acts on something else).
- A save sheet that a save step brought up is answered with its Save button (the user asked for it).
  Any other new dialog: the allow list dismisses it, else it is handed back untouched.
- Two contacts that fit the spoken name about equally: ask, never guess. A contact matched by sound
  ("Ryan Bains" for "Aaryan Bains") is read back from the chat header before anything is sent.

## Evals

`evals/tasks/` (see its report): a stateful mock world (`task/world/`), a scripted planner stand-in
(`task/scripted.rs`), a generator of about 700 tasks (templates x paraphrases x perturbations x
machine behaviours) and a table. The same cases run through the real agent and the laptop planner
with `agent/crates/nightfoll-agent/examples/task_agent_eval.rs`.
