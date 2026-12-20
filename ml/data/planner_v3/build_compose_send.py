#!/usr/bin/env python3
"""compose_send.jsonl: send versus type frames (docs/design/compose-send.md) and the reply, react, open-chat and in-app search skills (docs/design/app-skills.md).

The planner has no send tool. A send is `ui_type` of the verbatim span followed by `ui_key enter` (the send control of `nightfoll-agent::agent::skills` when the
app has no button), a draft is `ui_type` alone, a reply or reaction is a right click on the message by `screen:` description, the menu item and then the text or
the reaction. The `skill` field of a row names the skill of `nf-screen::skills` that reads the same request (compose, send, reply_to, react, open_item,
in_app_search); the tool names are the ones that code emits.

Rules held by every row (checked by the builder's own assertions):
  - the first verb decides: send, text, message, msg, tell, ping, dm, reply, whatsapp send; type, write, draft, put, enter, compose only draft;
  - the text is a contiguous verbatim span of the request (fillers dropped, one trailing full stop dropped), also when it contains "send" or profanity;
  - a trailing "and send it" after a type frame is typed only (text mode has no pause timings);
  - "send that message" or an explicit permission sends the draft the agent typed (a recent ui_type), else it is a question; a box the agent did not fill is never sent;
  - "tell me ...", "send me ..." and "tell us ..." are requests to the assistant, not messages.

  python3 -I ml/data/planner_v3/build_compose_send.py [--scale 1.0] [--seed 0]
"""

from __future__ import annotations

import argparse
import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common as C  # noqa: E402
import pools as P  # noqa: E402
import states as S  # noqa: E402
from build_demo_patterns import R, fix_i, prereq  # noqa: E402
from common import Vocab, ask, call, calls_target, pick, reply  # noqa: E402

LEAD = Vocab("cs_lead", ["", "", "", "could you ", "could you please ", "can you ", "please ", "i want you to ", "hey ", "okay ", "okay now ", "go ahead and ", "just ", "would you ",
                         "so ", "yo ", "hey nightfoll, ", "i'd like you to ", "i need you to ", "can you just ", "sorry, ", "alright, ", "now ", "also ", "and also ", "then "], 0.25)
LEAD_IN = Vocab("cs_lead_in", ["kindly ", "do one thing, ", "please do the needful and ", "i am telling you, ", "one request, ", "can you please do one thing and ", "just "], 0.3)
FILL = Vocab("cs_fill", ["uh ", "um ", "uhh ", "hmm ", "so ", "like ", "okay ", "yeah ", "all right ", "anyways "], 0.0)
FILL_EV = ["erm ", "ahh ", "well ", "right so ", "sort of "]

SEND_VERBS = Vocab("cs_send_verbs", ["send", "text", "message", "msg", "tell", "ping", "dm", "whatsapp"], 0.25)
TYPE_VERBS = Vocab("cs_type_verbs", ["type", "write", "draft", "put", "enter", "compose", "type in", "type out", "write down", "key in"], 0.25)

# send frames: {v} the verb, {n} the name, {m} the span (always last), {app} the app named
SEND_NAME_FIRST = Vocab("cs_send_name_first", ["{v} {n} {m}", "{v} {n} that {m}", "{v} {n} saying {m}", "{v} {n} a message saying {m}", "{v} {n} a message that says {m}",
                                               "{v} {n} a text saying {m}", "{v} {n} on {app} saying {m}", "{v} {n} on {app} {m}", "{v} {n} and say {m}", "{v} {n} a message {m}"], 0.25)
SEND_TO = Vocab("cs_send_to", ["{v} a message to {n} saying {m}", "{v} a message to {n} that says {m}", "{v} a text to {n} saying {m}", "{v} a message to {n} on {app} saying {m}",
                               "{v} to {n} on {app} saying {m}", "{v} {n} on {app}, {m}", "{v} a note to {n} saying {m}", "{v} the message to {n}: {m}", "{v} this to {n}: {m}"], 0.25)
SEND_HERE = Vocab("cs_send_here", ["send a message saying {m}", "send a message that says {m}", "send them {m}", "send a message in this chat saying {m}", "send the message {m}",
                                   "send back {m}", "send a text saying {m}", "text them {m}", "text back {m}", "message them saying {m}", "tell them {m}", "tell them that {m}",
                                   "message this chat {m}", "text this chat saying {m}", "reply to this chat saying {m}", "ping them saying {m}", "dm them {m}", "send this: {m}",
                                   "send this message: {m}", "write back saying {m}"], 0.25)
TYPE_FRAMES = Vocab("cs_type_frames", ["{v} {m}", "{v} {m} in the message box", "{v} in the chat {m}", "{v} {m} in the box", "{v} a message {m}", "{v} the text {m}", "{v} the message {m}",
                                       "{v} this: {m}", "{v} the following {m}", "{v} {m} here", "{v} in the text field {m}", "{v} in the message field {m}"], 0.25)
TYPE_NAME = Vocab("cs_type_name", ["{v} a message to {n} saying {m}", "{v} {n} a message saying {m}", "{v} a message for {n} that says {m}", "{v} to {n} {m}",
                                   "{v} a reply to {n} saying {m}", "{v} a text for {n}: {m}"], 0.25)
TYPE_TRAIL = Vocab("cs_type_trail", ["{v} {m} and send it", "{v} {m} and then send it", "{v} {m} and send", "{v} {m} then send it", "{v} {m} and hit send", "{v} {m} and press enter",
                                     "{v} {m} and send that", "{v} {m} and send the message"], 0.25)
TELL_TOPICS = {
    "joke": (["tell me a joke", "tell me something funny", "send me a joke", "tell us a joke", "make me laugh", "got any jokes for me"],
             ["Sure: why did the laptop get cold? It left its Windows open.", "Here's one: I told my computer I needed a break, and it went to sleep.",
              "Okay: why was the computer tired? It had too many tabs open."]),
    "can_do": (["tell me what you can do", "tell us about your features", "tell me what you are able to do", "send me a list of what you can do", "tell me your features"],
               ["I can open apps, change settings, move windows, search and click things for you.", "Open apps and sites, adjust volume and brightness, manage windows and type for you."]),
    "self": (["tell me about yourself", "tell us about yourself", "tell me who you are"],
             ["I'm NightFoll. I do things on your computer when you ask.", "I'm NightFoll, your voice assistant for this computer."]),
    "story": (["tell me a story", "tell us a story"],
              ["Sure: once there was a tiny laptop that dreamed of never running out of battery. The end.", "Once upon a time a cursor got lost on a huge screen, then found its way home. The end."]),
    "poem": (["send me a poem", "tell me a poem"], ["A short poem: tabs open, coffee cold, a quiet screen with stories told."]),
    "fact": (["tell me a fun fact", "tell me a riddle"], ["Here's a fun fact: the first computer bug was an actual moth.", "Here's one: what has keys but no locks? A keyboard."]),
    "news": (["tell me the news", "send me the news", "tell me what is happening today"],
             ["I can open a news site for you. Want me to?", "I can't read live news, but I can open a news site if you like."]),
    "music": (["send me some music", "send me ideas for dinner", "send me some recipes"],
              ["I can open a site or an app for that. Which one would you like?", "I can open something for you. Tell me which app or site."]),
}
TELL_ME = Vocab("cs_tell_me", [p for ps, _ in TELL_TOPICS.values() for p in ps], 0.25)
TELL_REPLY = {p: rs for ps, rs in TELL_TOPICS.values() for p in ps}

FOLLOW_SEND = Vocab("cs_follow", ["send that message", "send it", "yes send that", "send that", "go ahead and send", "okay send it now", "hit send", "press send", "send the message",
                                  "yes, send it", "send it now", "okay send", "yeah send it", "send the text", "please send it", "send that one", "now send it", "send", "yep send it",
                                  "do send it", "send it please", "go on and send it", "send the draft", "yes please send it"], 0.25)
FOLLOW_PERM = Vocab("cs_perm", ["i'm okay with you sending the message please go on", "you can send it", "yes you have my permission to send", "it's fine send it", "go ahead and send them",
                                "i am fine with you sending messages go on", "you are allowed to send it", "i give you permission to send that message", "sure, you can send",
                                "it's okay to send it", "yes i want you to send it", "i said you can send it"], 0.25)
FOLLOW_COMPLAIN = Vocab("cs_follow_c", ["you didn't send my message", "why didn't it send", "it didn't send the messages when i asked", "i asked you to send it", "the message is still in the box",
                                        "it never got sent", "you did not send that", "nothing was sent", "i told you to send it", "it is still sitting there, send it"], 0.25)
CANCEL = Vocab("cs_cancel", ["don't send it", "wait don't send that", "cancel that message", "no don't send", "stop, don't send it", "hold on, don't send it yet", "never mind, don't send"], 0.25)
CANCEL_R = ["Okay, I won't send it. The text stays in the box.", "Okay, not sending. The text is still in the box.", "Alright, I'll leave it unsent."]

REPLY_FR = Vocab("cs_reply", ["reply to {n}'s message saying {m}", "reply to the message from {n} saying {m}", "reply to {n} with {m}", "reply to the last message from {n} saying {m}",
                              "reply saying {m} to {n}'s message", "reply to {n}'s last message with {m}", "write back to {n} saying {m}", "reply to the message about {t} saying {m}",
                              "reply to {n}'s message {m}"], 0.25)
REPLY_DRAFT = Vocab("cs_reply_draft", ["draft a reply to {n}'s message saying {m}", "write a reply to {n} saying {m}", "type a reply to the message from {n}: {m}", "put a reply to {n}'s message saying {m}",
                                       "compose a reply to the last message from {n} saying {m}"], 0.25)
REPLY_BARE = Vocab("cs_reply_bare", ["reply to {n}'s message", "reply to the message from {n}", "reply to the last message from {n}", "start a reply to {n}'s message", "reply to the message about {t}"], 0.25)
TOPICS = ["the meeting", "the invoice", "dinner", "the trip", "the party", "the project", "the exam", "the deadline", "the tickets", "the flat"]
REACT_FR = Vocab("cs_react", ["react to {n}'s message with a {e}", "react with a {e} to {n}'s last message", "give {n}'s message a {e}", "put a {e} on the message from {n}",
                              "react {e} to {n}'s message", "send a {e} reaction to {n}'s last message", "react to the message about {t} with a {e}", "add a {e} reaction to {n}'s message"], 0.25)
OPEN_CHAT = Vocab("cs_open_chat", ["open the chat with {n}", "open {n}'s chat", "go to the chat with {n}", "open the chat called {n}", "open my conversation with {n}", "open the {n} chat",
                                   "pull up the chat with {n}", "open {n} chat in {app}", "open the chat called {n} in {app}"], 0.25)
SEARCH_IN = Vocab("cs_search_in", ["search for {q} in {app}", "look for {q} in {app}", "find {q} in {app}", "in {app} search for {q}", "search {app} for {q}", "search for {q} here"], 0.25)
QUERIES = Vocab("cs_queries", ["invoice", "train tickets", "the pdf", "meeting notes", "birthday", "photos", "address", "the link", "project plan", "otp", "resume", "location"], 0.25)

EMOJI_DESC = {"thumbs up": "thumbs up", "heart": "heart", "laughing": "laughing", "fire": "fire", "clap": "clap", "crying": "crying", "pray": "folded hands", "party popper": "party popper",
              "eyes": "eyes", "smile": "smile", "100": "100", "wow": "wow", "check mark": "check mark", "sad": "sad", "angry": "angry"}
MSG_TITLE_APPS = {"Slack": "{n} - Direct message"}


def chat_state(r: R, app: str, title: str | None, running_front=True) -> S.State:
    st = r.state(running=[app], front=app)
    if title:
        st.snapshot["window_title"] = title
    else:
        st.snapshot.pop("window_title", None)
    return st


class CR(R):
    def lead(self) -> str:
        if self.rng.random() < 0.25:
            return LEAD_IN.pick(self.rng, self.mode)
        return LEAD.pick(self.rng, self.mode)

    def fill(self) -> str:
        pool = FILL_EV if self.mode == "eval" else FILL.train
        return pick(self.rng, pool) if self.rng.random() < 0.35 else ""

    def build(self, frame: str, msg: str | None, **kw) -> tuple[str, str | None]:
        """The request text and the span as it stands in it. Fillers go before the verb or between verb and name, never inside or after the span."""
        s = frame.format(m="\x00", **kw) if msg is not None else frame.format(**kw)
        parts = s.split(" ", 1)
        if len(parts) == 2 and self.rng.random() < 0.3 and msg is not None:
            fl = self.fill()
            s = parts[0] + " " + fl + parts[1] if fl else s
        text = self.lead() + self.fill() + s
        text = text[0].upper() + text[1:]
        if msg is not None:
            text = text.replace("\x00", msg)
        else:
            text += pick(self.rng, ["", ".", ""]) if not text.endswith("?") else ""
        # a message ending in terminal punctuation ends the request; otherwise STT adds a full stop that the span drops
        if msg is not None and not re.search(r"[.?!]$", text):
            text += pick(self.rng, ["", ".", ""])
        return fix_i(text), msg


def span_of(text: str, msg: str) -> str:
    """The verbatim span as the skill would take it: the msg with one trailing full stop dropped (it is never followed by anything in these requests)."""
    assert msg in text, (msg, text)
    return msg.rstrip(".").strip() if msg.endswith(".") else msg


def pick_msg(r: R, with_send=False) -> str:
    for _ in range(30):
        m = r.v(P.MESSAGES)
        if not with_send or "send" in m.lower() or re.search(r"fuck|bullshit|damn", m):
            return m
    return m


def sendish(rng, m: str) -> bool:
    return "send" in m.lower()


def chat_ctx(r: R, name: str, want_open: bool, app: str | None = None, app_front: bool = True):
    """(app, state, pre calls, click calls): chat of `name` open, or another chat open, or the app not in front."""
    rng = r.rng
    app = app or r.v(P.MSG_APPS)
    other = r.v(P.NAMES)
    if other == name:
        other = "Team chat" if name != "Team chat" else "Family"
    if app_front:
        st = chat_state(r, app, name if want_open else (other if rng.random() < 0.7 else None))
        pre: list[dict] = []
    else:
        st = r.state(running=[app] if rng.random() < 0.6 else [], absent=[] if True else [app], show_apps=True) if rng.random() < 0.6 else r.state(absent=[app], show_apps=False)
        pre = prereq(st, r.platform, app, rng)
    click = [] if (want_open and app_front) else [call("ui_click", ref=f"screen:the {name} chat")]
    return app, st, pre, click


def mk(cat, skill, frame, request, target, state, recent=None, **extra):
    return dict(cat=cat, request=request, target=target, state=state, recent=recent, skill=skill, frame=frame, **extra)


def f_send_name(r: R):
    rng = r.rng
    n, m = r.v(P.NAMES), pick_msg(r, with_send=rng.random() < 0.3)
    v = r.v(P.SEND_VERBS if False else SEND_VERBS)
    fr = r.v(SEND_NAME_FIRST)
    use_app = "{app}" in fr
    app = r.v(P.MSG_APPS)
    req, _ = r.build(fr, m, v=v, n=n, app=app)
    want_open = rng.random() < 0.4
    app_front = rng.random() < 0.7
    app_, st, pre, click = chat_ctx(r, n, want_open, app, app_front=app_front or not use_app)
    calls = pre + click + [call("ui_type", text=span_of(req, m)), call("ui_key", chord="enter")]
    return mk("send_name", "send", "send", req, calls_target(*calls), st, span=span_of(req, m), verb=v)


def f_send_to(r: R):
    rng = r.rng
    n, m = r.v(P.NAMES), pick_msg(r, with_send=rng.random() < 0.3)
    v = r.v(SEND_VERBS)
    fr = r.v(SEND_TO)
    app = r.v(P.MSG_APPS)
    req, _ = r.build(fr, m, v=v, n=n, app=app)
    app_, st, pre, click = chat_ctx(r, n, rng.random() < 0.35, app, app_front=("{app}" not in fr) or rng.random() < 0.65)
    calls = pre + click + [call("ui_type", text=span_of(req, m)), call("ui_key", chord="enter")]
    return mk("send_to", "send", "send", req, calls_target(*calls), st, span=span_of(req, m), verb=v)


def f_send_here(r: R):
    rng = r.rng
    m = pick_msg(r, with_send=rng.random() < 0.3)
    fr = r.v(SEND_HERE)
    v = fr.split()[0]
    req, _ = r.build(fr, m)
    n = r.v(P.NAMES)
    app = r.v(P.MSG_APPS)
    if rng.random() < 0.8:
        st = chat_state(r, app, n)
        return mk("send_here", "send", "send", req, calls_target(call("ui_type", text=span_of(req, m)), call("ui_key", chord="enter")), st, span=span_of(req, m), verb=v)
    st = r.state()  # no chat app in front and nobody named: ask
    return mk("send_missing", "send", "send", req, ask(pick(rng, ["Which chat should I send it to?", "Who should I send that to?", "Which app and chat should I use?"])), st, verb=v)


def f_send_nowhere(r: R):
    """A name but the front app is not a messenger and no app is named: ask which app."""
    rng = r.rng
    n, m = r.v(P.NAMES), pick_msg(r)
    v = r.v(SEND_VERBS)
    req, _ = r.build(r.v(SEND_NAME_FIRST).replace(" on {app}", ""), m, v=v, n=n)
    front = pick(rng, ["Finder", "Safari", "Terminal", "Notes", "Preview"] if r.platform == "macos" else ["File Explorer", "Edge", "Notepad", "Windows Terminal"])
    st = r.state(running=[front], front=front)
    return mk("send_missing", "send", "send", req, ask(pick(rng, [f"Which app should I use to message {n}?", f"Where should I send it to {n}, WhatsApp or another app?",
                                                                   f"Which app is {n}'s chat in?"])), st, verb=v)


def f_type(r: R):
    rng = r.rng
    m = pick_msg(r, with_send=rng.random() < 0.4)
    v = r.v(TYPE_VERBS)
    fr = r.v(TYPE_FRAMES)
    req, _ = r.build(fr, m, v=v)
    app = r.v(P.MSG_APPS)
    n = r.v(P.NAMES)
    st = chat_state(r, app, n if rng.random() < 0.8 else None)
    return mk("type", "compose", "type", req, calls_target(call("ui_type", text=span_of(req, m))), st, span=span_of(req, m), verb=v)


def f_type_trail(r: R):
    rng = r.rng
    m = pick_msg(r, with_send=rng.random() < 0.3)
    v = r.v(TYPE_VERBS)
    fr = r.v(TYPE_TRAIL)
    req = r.build(fr.replace("{m}", "\x01"), None, v=v)[0].replace("\x01", m)
    app = r.v(P.MSG_APPS)
    st = chat_state(r, app, r.v(P.NAMES))
    # "and send it" without a pause is not a command: the text is typed and the host asks about sending
    return mk("type_trail_send", "compose", "type", req, calls_target(call("ui_type", text=m.rstrip("."))), st, span=m, verb=v)


def f_type_name(r: R):
    rng = r.rng
    n, m = r.v(P.NAMES), pick_msg(r)
    v = r.v(TYPE_VERBS)
    fr = r.v(TYPE_NAME)
    req, _ = r.build(fr, m, v=v, n=n)
    app, st, pre, click = chat_ctx(r, n, rng.random() < 0.4, None, app_front=True)
    return mk("type_name", "compose", "type", req, calls_target(*(pre + click + [call("ui_type", text=span_of(req, m))])), st, span=span_of(req, m), verb=v)


def draft_recent(m: str, ok=True):
    return [S.recent_item("ui_type", {"text": m}, ok, f"Typed {len(m)} characters.")]


def f_follow(r: R):
    rng = r.rng
    app = r.v(P.MSG_APPS)
    n = r.v(P.NAMES)
    m = pick_msg(r)
    kind = rng.choices(["send", "perm", "none", "complain", "cancel"], [40, 20, 14, 16, 10])[0]
    st = chat_state(r, app, n)
    sendc = calls_target(call("ui_key", chord="enter"))
    if kind == "send":
        return mk("follow_send", "send", "send", r.say(r.v(FOLLOW_SEND), lead=False, plain=0.2), sendc, st, draft_recent(m))
    if kind == "perm":
        return mk("follow_permission", "send", "send", r.say(r.v(FOLLOW_PERM), lead=False, plain=0.2), sendc, st, draft_recent(m))
    if kind == "complain":
        return mk("follow_complaint", "send", "send", r.say(r.v(FOLLOW_COMPLAIN), lead=False, plain=0.2), sendc, st, draft_recent(m))
    if kind == "cancel":
        return mk("follow_cancel", "send", "send", r.say(r.v(CANCEL), lead=False, plain=0.2), reply(pick(rng, CANCEL_R)), st, draft_recent(m))
    txt = pick(rng, FOLLOW_SEND.train + FOLLOW_SEND.eval) if False else None
    pool = [FOLLOW_SEND, FOLLOW_PERM][rng.randrange(2)]
    ask_t = ask(pick(rng, ["I have not typed anything to send. What should I send?", "There is nothing typed to send yet. What should I write?",
                           "I don't have a message ready. What should I send, and to whom?"]))
    rec = None if rng.random() < 0.6 else [S.recent_item("app_focus", {"app": app}, True, f"Focused {app}")]
    return mk("follow_nodraft", "send", "send", r.say(r.v(pool), lead=False, plain=0.2), ask_t, st, rec)


def f_tell_me(r: R):
    rng = r.rng
    core = r.v(TELL_ME)
    req = r.say(core, lead=False, plain=0.3)
    text = pick(rng, TELL_REPLY[core])
    return mk("tell_me", "none", "none", req, ask(text) if "?" in text else reply(text), r.state())


def msg_desc(n: str, t: str | None = None, last=False) -> str:
    return f"the message from {n}" if not t else f"the message about {t}"


def f_reply(r: R):
    rng = r.rng
    n, m = r.v(P.NAMES), pick_msg(r)
    t = pick(rng, TOPICS)
    app = r.v(P.MSG_APPS)
    st = chat_state(r, app, n if rng.random() < 0.7 else r.v(P.NAMES))
    k = rng.choices(["reply", "draft", "bare"], [60, 25, 15])[0]
    if k == "bare":
        fr = r.v(REPLY_BARE)
        req, _ = r.build(fr, None, n=n, t=t)
        desc = f"the message about {t}" if "{t}" in REPLY_BARE.train + REPLY_BARE.eval and "about" in fr else f"the message from {n}"
        calls = [call("ui_click", ref=f"screen:{desc}", button="right"), call("ui_click", ref="screen:Reply")]
        return mk("reply_bare", "reply_to", "send", req, calls_target(*calls), st)
    fr = r.v(REPLY_FR if k == "reply" else REPLY_DRAFT)
    req, _ = r.build(fr, m, n=n, t=t)
    desc = f"the message about {t}" if "about" in fr else f"the message from {n}"
    calls = [call("ui_click", ref=f"screen:{desc}", button="right"), call("ui_click", ref="screen:Reply"), call("ui_type", text=span_of(req, m))]
    if k == "reply":
        calls.append(call("ui_key", chord="enter"))
    return mk("reply" if k == "reply" else "reply_draft", "reply_to", "send" if k == "reply" else "type", req, calls_target(*calls), st, span=span_of(req, m))


def f_react(r: R):
    rng = r.rng
    n, e, t = r.v(P.NAMES), r.v(P.EMOJIS), pick(rng, TOPICS)
    fr = r.v(REACT_FR)
    req, _ = r.build(fr, None, n=n, e=e, t=t)
    desc = f"the message about {t}" if "about" in fr else f"the message from {n}"
    app = r.v(P.MSG_APPS)
    st = chat_state(r, app, n if rng.random() < 0.5 else r.v(P.NAMES))
    calls = [call("ui_click", ref=f"screen:{desc}", button="right"), call("ui_click", ref="screen:React"), call("ui_click", ref=f"screen:the {EMOJI_DESC[e]} reaction")]
    return mk("react", "react", "none", req, calls_target(*calls), st)


def f_open_chat(r: R):
    rng = r.rng
    n = r.v(P.NAMES)
    app = r.v(P.MSG_APPS)
    fr = r.v(OPEN_CHAT)
    req, _ = r.build(fr, None, n=n, app=app)
    front = rng.random() < 0.6 or "{app}" not in fr
    if "{app}" in fr and not front:
        st = r.state(running=[app]) if rng.random() < 0.6 else r.state(absent=[app], show_apps=False)
        pre = prereq(st, r.platform, app, rng)
    else:
        st, pre = chat_state(r, app, r.v(P.NAMES) if rng.random() < 0.5 else None), []
    return mk("open_chat", "open_item", "none", req, calls_target(*(pre + [call("ui_click", ref=f"screen:the {n} chat")])), st)


def f_search_in(r: R):
    rng = r.rng
    q, app = r.v(QUERIES), r.v(P.MSG_APPS)
    fr = r.v(SEARCH_IN)
    req, _ = r.build(fr, None, q=q, app=app)
    here = "{app}" not in fr
    if here or rng.random() < 0.6:
        st, pre = chat_state(r, app, None), []
    else:
        st = r.state(running=[app]) if rng.random() < 0.6 else r.state(absent=[app], show_apps=False)
        pre = prereq(st, r.platform, app, rng)
    mod = "cmd" if r.platform == "macos" else "ctrl"
    return mk("search_in_app", "in_app_search", "none", req, calls_target(*(pre + [call("ui_key", chord=f"{mod}+f"), call("ui_type", text=q)])), st)


FAMILIES = [(f_send_name, 900), (f_send_to, 450), (f_send_here, 330), (f_send_nowhere, 110), (f_type, 650), (f_type_trail, 330), (f_type_name, 250), (f_follow, 700),
            (f_tell_me, 90), (f_reply, 320), (f_react, 210), (f_open_chat, 160), (f_search_in, 110)]


def generate(rng: random.Random, mode: str, scale: float) -> list[dict]:
    items = []
    for fn, n in FAMILIES:
        k = max(1, round(n * scale * (1.0 if mode == "train" else 0.13)))
        got, tries, seen = 0, 0, set()
        while got < k and tries < k * 15:
            tries += 1
            r = CR(rng, mode, "macos" if rng.random() < 0.7 else "windows")
            try:
                it = fn(r)
            except RuntimeError:
                continue
            key = (it["request"], json.dumps(it["target"], sort_keys=True))
            if key in seen:
                continue
            seen.add(key)
            it["platform"], it["mode"], it["family"] = r.platform, mode, fn.__name__[2:]
            items.append(it)
            got += 1
    return items


def check_rules(it: dict) -> None:
    """The invariants of the design, asserted on every row."""
    t, req = it["target"], it["request"]
    if t["kind"] != "calls" or it.get("span") is None:
        return
    typed = [c for c in t["calls"] if c["name"] == "ui_type"]
    sent = any(c["name"] == "ui_key" and c["arguments"].get("chord") == "enter" for c in t["calls"])
    if typed:
        txt = typed[0]["arguments"]["text"]
        assert txt in req or txt.rstrip(".") in req, (txt, req)
    if it["frame"] == "type":
        assert not sent, req
    if it["frame"] == "send":
        assert sent, req


def build(seed: int, scale: float):
    rng = random.Random(seed)
    items = generate(rng, "train", scale) + generate(rng, "eval", scale)
    for it in items:
        check_rules(it)
    rd = C.render([S.render_req(it["state"], it["request"], it.get("recent")) for it in items])
    rows = [C.make_row("compose_send", it["cat"], it["platform"], "eval" if it["mode"] == "eval" else "train", d, it["request"], it["target"], family=it["family"],
                       skill=it["skill"], frame=it["frame"], span=it.get("span")) for it, d in zip(items, rd)]
    kept = C.finalize(rows, seed)
    return kept, dict(C.finalize.dropped)  # type: ignore[attr-defined]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--scale", type=float, default=1.0)
    ap.add_argument("--out", default=str(C.OUT / "compose_send.jsonl"))
    a = ap.parse_args()
    rows, dropped = build(a.seed, a.scale)
    C.write_jsonl(Path(a.out), rows)
    info = C.split_counts(rows)
    info["dropped"] = dropped
    Path(a.out).with_suffix(".counts.json").write_text(json.dumps(info, indent=1, sort_keys=True))
    print(json.dumps({k: info[k] for k in ("rows", "by_split", "by_target", "dropped")}, indent=1))
    print(Counter(r["category"] for r in rows).most_common())


if __name__ == "__main__":
    main()
