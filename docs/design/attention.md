# Attention: what the user means by "it", "that", "the video"

Crate `nf-attention` (pure logic, 25 tests), executor extra `attention_read` (Swift), agent wiring in
`agent/crates/nightfoll-agent/src/agent/attention.rs`, config `[attention]`.

## The view

`attention_read` returns the visible windows front to back with their visible share, the page URL of
browser windows and the accessibility trees of the top windows (including windows behind the front
one). Chromium and Electron apps get `AXManualAccessibility` once per pid so that the page is exposed.
`Attention::build` ranks the windows: the front window, then visible windows by z-order and visible
share, mostly hidden windows last, the host terminal after the other visible windows (the user
talks to the agent from it, so it is rarely what "the browser" or "the video" means). Referents
resolve in this order: front window, visible z-order, running apps, installed apps. A name the user
says explicitly always overrides the ranking.

## Routes (in `pipeline`)

1. Before the fast path: short-video steps and social actions (`attention_actions`).
   - "next video", "swipe", "next reel", "next short", "previous video" on a window that shows YouTube
     Shorts, Reels or TikTok (from the address, the title or the Shorts player controls) is one step
     in the feed, never `media_next`. A window in front takes the arrow key; a window behind takes one
     wheel step at its centre (`ui_scroll`, dy 3 or -3), which does not bring it forward. A watch page
     is left to the media key.
   - like, unlike, open comments, close comments, save, unsave, share act on the item in view: the
     control nearest the middle of the window. Each is verified by reading the page again (like button
     state, comments panel open or closed, save state). Order of tries: tree control, key (Escape for
     comments, only when that window is in front), grounder with a `screen:` ref. A click that the page
     does not confirm is reported as such, never as done. Share only opens the sheet.
2. After the fast path (`attention_open`): "open / click / go to / show / play X".
   - an exact running app with "open" or "go to" is focused (normal path);
   - the word "app" or "application" is a launch;
   - a visible label on the attended windows that matches (exact, plural, fuzzy and sound-alike layers
     of `nf-fuzzy`, so "shots" finds "Shorts") is clicked by ref; two different labels that fit about
     equally are a question; a site the fast path found is replaced only by a close match;
   - an unknown short label with nothing resolved is grounded on the attended window;
   - otherwise running app, installed app, website, as before.

## Flags and limits

`[attention] enabled` (default on, needs the executor extra), `planner_block` (default off: adds an
`[attention]` summary to the planner context; changes the prompt, so it waits for a live regression),
`ground`, `short_video`, `social`, `trees`, `max_nodes`, `reuse_ms`. Window titles and labels stay in
memory; the report carries counts only. `Agent::attention_vocabulary()` offers the visible labels and
app names as speech-recognition bias words; `Agent::attended_browser()` is the browser the user means
by "the browser" (for the browser tools, owned by the demo-fixes workstream, not yet wired).

## Tests

Unit tests in `nf-attention` (mocked trees), `agent/crates/nightfoll-agent/tests/attention_e2e.rs`
(the demo log: terminal in front, Shorts behind it; mock executor, no real input), Swift tests in
`exec/mac`. The live regression rows `demo5` run on the mock executor (no `attention_read`) and guard
the old routes; the attention routes need a real screen and a user trial.
