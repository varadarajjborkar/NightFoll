#!/usr/bin/env python3
"""Generate evals/chains/gate_cases.jsonl: labelled utterances for the command gate.

Labels: command, question, remark. The first block is hand written from the live demos (the
"I'm out." and ramble failures included); the second block is built from templates.
"""
import json
import pathlib

OUT = pathlib.Path(__file__).with_name("gate_cases.jsonl")

COMMANDS = [
    "close the tab", "please open WhatsApp", "could you open the camera", "can you turn the volume down",
    "uh okay, close the chess game", "I want to open Chrome", "I need you to close this window",
    "let's open Notes", "go ahead and send it", "open Safari and then search for cats",
    "play the next video", "scroll down a bit", "take a screenshot", "switch to the first tab",
    "mute the sound", "turn on dark mode", "minimize this window", "type hello there",
    "click the send button", "pause the music", "open the video of Speed reaching 1 million subscribers",
    "find the cheapest charger", "hey, could you please quit Slack", "now press enter",
    "so the planner and the decision model should work together in order to have a chain and then please close WhatsApp now",
    "like this post", "go back", "refresh the page", "show me my downloads", "text Alex that I am late",
    "dark mode", "whatsapp", "volume up",
    "open it", "close that", "send it", "undo that", "go to the second tab", "pull up my notes",
    "can you please pause this", "would you open my email", "I'd like to see my downloads",
    "next song", "stop", "cancel that", "yeah close it", "right, open Safari", "okay now scroll up",
    "move this window to the left", "set the volume to thirty percent", "search for rust tutorials",
    "read my last email", "add milk to my list", "call mom",
    "and the other window again", "that one too", "the second one", "another one", "the same again",
    "Uh I just wanted uh Reddit, not subreddit Reddit. Mm-hmm.", "You didn't search Reddit on Chrome.",
    "It requires a double click.", "you forgot to send it", "I meant close the other tab",
]
QUESTIONS = [
    "what time is it", "how do I turn on dark mode", "is Safari open?", "why is it slow?",
    "what is the battery level", "which tab is playing the sound", "are you listening", "do you see my screen",
    "where is the downloads folder", "who is on the call", "how many tabs are open",
]
REMARKS = [
    "I'm out.", "it's really slow today", "that was funny", "the planner and the decision should work together",
    "I think the chain is not ready yet", "this is great", "thanks", "yeah it works now",
    "it won't be able to do two things at once", "hmm that is odd", "nice", "I was thinking about the demo",
    "the weather is bad today", "he said he would call later", "that looks wrong to me",
    "First of all I would want to close the loop because the chain is not ready to make a demo sort of thing and even if I say so it does not have that much of idea so the planner and the decision should work together I guess in order to have a chain of actions or states in the future",
    "so I was saying the app should be quiet by default and only speak when it needs to ask something about a risky action",
    "it keeps opening the wrong thing and I do not know why",
    "we should talk about the budget tomorrow",
    "my laptop is almost out of battery",
    "I like this song", "I opened that yesterday", "the video was too long", "she closed the door",
    "I think I will take a break", "it would be nice if it just worked", "okay that makes sense",
    "I was going to quit but then I stayed", "the send button is on the right", "this tab is a mess",
    "you did that wrong", "good job", "that is not what I meant", "you didn't do that right",
    "you never listen", "I wanted that to work", "it requires a lot of memory",
]

with OUT.open("w") as f:
    for label, items in (("command", COMMANDS), ("question", QUESTIONS), ("remark", REMARKS)):
        for t in items:
            f.write(json.dumps({"text": t, "label": label}) + "\n")
print(f"wrote {sum(map(len, (COMMANDS, QUESTIONS, REMARKS)))} cases to {OUT}")
