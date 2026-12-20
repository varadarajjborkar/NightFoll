# Generic app skills

Goal: what a person sees (a search bar, a message box, a send button, a list of chats, message
bubbles, a context menu) a program can see too, in any app, without a rule per app.

## Layers

1. Affordance layer (`nf-screen::afford`): classifies each accessibility element as
   search_field, message_composer, send_button, chat_row, message_bubble, menu action (reply,
   react, ...), reaction, toolbar_button, dialog_button, tab. Features are role, label, position
   relative to the window, neighbours, time and sender patterns. No app names. Fixtures under
   `crates/nf-screen/tests/fixtures` cover WhatsApp, Messages, Slack, Telegram, Discord, Signal,
   Teams, Outlook, Gmail web, Mail and an unknown app (Zaptalk); `affordance.rs` scores them,
   with a held-out group written after the rules were frozen.
2. Skills (`nf-screen::skills`): pure step machines `Runner::next(scene, last_result) -> Next`
   where `Next` is `Do` (a tool call, a grounder click, or a send), `Done`, `Ask`, `Fail` or
   `Decline`. in_app_search, open_item, compose (never sends), send, reply_to, react. The
   machine only reads the screen state, so tests drive it with a simulator (`tests/common/sim.rs`).
3. Request reading (`nf-screen::request`): `plan_request(text, timings) -> Plan`, see
   `compose-send.md`.
4. Agent wiring (`nightfoll-agent::agent::skills`): reads the screen, sends each move through
   the safety gate and floor, waits for the screen to settle, handles the send countdown and
   the question. Config `[compose]`. Falls back to the planner when a plan declines before
   doing anything.

## Behaviours worth knowing

- Reply and react: right click the message bubble (a hover toolbar when the right click shows
  nothing, Slack), pick the menu action, then type; reactions go through the picker's search or
  a one-click reaction bar (Telegram), or the Messages tapback popover.
- Which message: "the message about the meeting", "his last message", "the one from Priya";
  two equal fits are a question.
- A thin accessibility tree falls back to the grounder once.
- Known classifier gap: an inbox row in a mail window with a compose pane open can be read as a
  message bubble (see `gmail_compose.tree`).
