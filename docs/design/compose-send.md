# Compose and send: when "send" is a command and when it is text

Status: implemented in `nf-screen::request` (reading the request), `nf-screen::skills`
(step machines) and `nightfoll-agent::agent::skills` (safety gate, countdown, confirmation).

## Problem

"Send" is both a command ("send hi to Vaibhav") and ordinary text ("type can you send me the
notes"). Sending reaches another person and cannot be taken back, so a wrong guess costs far more
than a question. Typing is cheap and reversible.

## Rules

1. The first verb of the request, after politeness ("hey", "please", "could you", fillers), is
   the frame. Send frame: send, text, message, msg, tell, ping, dm, reply, "write back". Type
   frame: type, write, draft, put, enter, compose. Every later "send" is content.
2. The content is always a contiguous, verbatim span of the transcript (fillers dropped, one
   trailing full stop dropped). Nothing is paraphrased or completed. The report keeps the span
   offsets, never the text.
3. A trailing "and send it" (also "then send", "and hit send") after a type frame is a command
   only when the speech engine's word timings show a pause of at least 400 ms before it
   (`PAUSE_MS`). Without timings (text mode) or without the pause it is a question: the text is
   typed and the agent asks "Should I send it?".
4. A separate follow-up "send", "send it", "yes send that" sends the current draft. The draft is
   the one the agent typed (kept for `compose.draft_ttl_s`, 60 s). A box that holds text the
   agent did not type is never auto-sent: it is a question.
5. "tell me a joke", "send me ...", "tell us about ..." are requests to the assistant, not
   messages: no plan, the planner gets them.
6. Name first ("send Vaibhav I'll be late") is resolved on screen: the chat list is matched with
   the sound-alike matcher (Indian names included: Shrikanthan, Ragunathan, Kartikeyan,
   Harshvardan). One clear match opens the chat, two close ones are a question, none searches the
   app's search field once, and a capitalised unknown name is never typed into the open chat.

## Checks before a send

Every explicit send runs these; any failed check turns the automatic send into a question.

- the box holds exactly the text the agent typed (compared after normalising white space);
- the open chat is the one the agent typed in, and the chat header matches the recipient asked
  for (the request said "here" or the chat is already open counts as matching);
- the text was read back from the accessibility tree after typing;
- the user said to send (a trailing "and send it" without a pause is not enough);
- the agent typed the text itself (a box holding other text is never auto-sent).

The send control is the send button next to the box, or Enter when the app has none. After the
press the skill checks that the box emptied or that a bubble of the user's own shows the text,
and reports "Sent" or that the text is still in the box.

## Auto send

`compose.auto_send` (default true) and `compose.auto_send_ms` (default 2500). With every check
passed and an explicit send frame, the agent shows "Sending to <chat> in 2s: <text>" through the
status hook and waits. Saying "stop", double Escape, or touching the mouse or keyboard cancels
it; the text stays in the box. With `auto_send = false`, or any failed check, the agent asks
instead. `safety.confirm_policy = "deny"` never sends; `allow` does not skip the question for a
doubtful send.

## Word timings

`Transcript.words` (optional, empty in text mode) carries `{word, start_ms, end_ms}`.
`nf-voice` builds it from the sherpa-onnx Parakeet token timestamps (tokens grouped at the
sentencepiece word marker, token durations when the decoder gives them, else 80 ms). If the
lexicon snapper changes the number of words, the timings are dropped and the pause rule falls
back to asking.

## Privacy

Reports, traces and logs carry the intent, the rule that fired, step names and counts, never the
typed text. The countdown line on screen is the one place the text is shown.
