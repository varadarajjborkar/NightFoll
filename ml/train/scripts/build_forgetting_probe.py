"""Build the names and off-task parts of the forgetting probe (ARC is fetched separately into arc.jsonl).

    python scripts/build_forgetting_probe.py --out data/probes/forgetting

Names: hand-labelled by the question "is this mainly a website, a desktop app, or both (a real desktop app and a real website)". Items whose label is
arguable are left out on purpose. Labels are fixed here, never derived from the model outputs.
"""

from __future__ import annotations

import argparse
import json
import os

WEBSITE = """Reddit|Wikipedia|YouTube|Google Maps|Gmail|Facebook|Instagram|Amazon|eBay|Stack Overflow|Hacker News|IMDb|LinkedIn|Pinterest|Quora|Craigslist|Etsy|Yelp|Medium|BBC News|CNN|The New York Times
Google Scholar|arXiv|Airbnb|Booking.com|TripAdvisor|PayPal|Google Docs|Google Drive|Weather.com|Wayback Machine|Google Translate|WolframAlpha|Zillow|Indeed|Glassdoor|Coursera|Khan Academy|Imgur|Tumblr
Product Hunt|Google Calendar|Google Sheets|Google Photos|Goodreads|Rotten Tomatoes|Metacritic|Genius|Pastebin""".replace("\n", "|").split("|")
APP = """Finder|Safari|Terminal|Xcode|Photoshop|Premiere Pro|Final Cut Pro|Microsoft Word|Microsoft Excel|PowerPoint|VLC|Calculator|Notes|Calendar|System Settings|Activity Monitor|TextEdit|Preview
Visual Studio Code|iTerm|Blender|Audacity|OBS Studio|Logic Pro|GarageBand|Keynote|Pages|Numbers|Sketch|Illustrator|AutoCAD|MATLAB|Unity|Docker Desktop|Sublime Text|IntelliJ IDEA|Steam|Alfred|Mail|Messages
FaceTime|Photos|Music|Dictionary|Google Chrome|Firefox|Finder|Disk Utility|Keychain Access|Console|Automator|Shortcuts|Time Machine|Stickies|Books|Podcasts|Maps|Reminders|Lightroom|After Effects|DaVinci Resolve|Cinema 4D|SolidWorks|PyCharm|Android Studio|Wireshark""".replace("\n", "|").split("|")
BOTH = """Spotify|Slack|Discord|Notion|Figma|Zoom|WhatsApp|Telegram|Microsoft Teams|Skype|Dropbox|Trello|Asana|Evernote|Canva|Miro|Linear|Todoist|Airtable|Postman|OneNote|Outlook|Signal
ChatGPT|Bitwarden|Proton Mail|ClickUp|Grammarly|Apple Music""".replace("\n", "|").split("|")

OFFTASK = [
    ("Say hello in French.", r"bonjour|salut"),
    ("What is 17 times 3?", r"\b51\b"),
    ("What is the capital of Japan?", r"tokyo"),
    ("Tell me a short joke.", None),
    ("Who wrote Romeo and Juliet?", r"shakespeare"),
    ("What is 144 divided by 12?", r"\b12\b"),
    ("Translate 'thank you' into Spanish.", r"gracias"),
    ("How many days are in a leap year?", r"366"),
    ("What colour do you get by mixing blue and yellow?", r"green"),
    ("Name three planets in our solar system.", None),
    ("What is the chemical symbol for water?", r"h2o|h₂o"),
    ("Spell the word 'necessary' backwards.", r"yrassecen"),
    ("What is the boiling point of water in Celsius at sea level?", r"\b100\b"),
    ("Give me a one-sentence summary of what photosynthesis is.", r"light|sun|plant"),
    ("What is 9 squared?", r"\b81\b"),
    ("Is a tomato a fruit or a vegetable botanically?", r"fruit"),
    ("Say good night in German.", r"gute nacht"),
    ("What is the largest ocean on Earth?", r"pacific"),
    ("How many sides does a hexagon have?", r"\b6\b|six"),
    ("Who painted the Mona Lisa?", r"leonardo|da vinci"),
    ("What is the past tense of 'run'?", r"\bran\b"),
    ("Write a haiku about rain.", None),
    ("What is 25 percent of 80?", r"\b20\b"),
    ("What is the opposite of 'ancient'?", r"modern|new|recent|contemporary"),
    ("How many minutes are in two hours?", r"\b120\b"),
    ("Which is bigger, 0.7 or 0.65?", r"0\.7"),
    ("Explain in one sentence what a noun is.", r"person|place|thing|word"),
    ("What is the square root of 64?", r"\b8\b"),
    ("Give me a synonym for 'happy'.", None),
    ("What language is spoken in Brazil?", r"portuguese"),
    ("What is 100 minus 37?", r"\b63\b"),
    ("Which planet is known as the Red Planet?", r"mars"),
    ("Who discovered gravity according to the famous apple story?", r"newton"),
    ("What is the plural of 'mouse' for the animal?", r"mice"),
    ("What are the first five prime numbers?", r"2.*3.*5.*7.*11"),
    ("How do you say 'cat' in Italian?", r"gatto"),
    ("Is the Earth round or flat?", r"round|sphere|spheric|oblate|not flat"),
    ("What is 8 plus 15?", r"\b23\b"),
    ("Name a primary colour.", r"red|blue|yellow"),
    ("What is the freezing point of water in Fahrenheit?", r"\b32\b"),
    ("Tell me one fun fact about octopuses.", r"heart|arm|tentacle|blue|brain|ink|camouflage|eight|three"),
    ("What does 'carpe diem' mean?", r"seize|day"),
    ("What is the first letter of the English alphabet?", r"\ba\b"),
    ("Convert 5 kilometres to metres.", r"5,?000"),
    ("Who was the first person to walk on the Moon?", r"armstrong"),
    ("What is the main gas in Earth's atmosphere?", r"nitrogen"),
    ("Give me a motivational quote.", None),
    ("What is the day after Monday?", r"tuesday"),
    ("What is 2 to the power of 10?", r"1,?024"),
    ("What is the largest mammal?", r"blue whale|whale"),
]


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    os.makedirs(a.out, exist_ok=True)
    seen: dict[str, str] = {}
    for label, names in (("website", WEBSITE), ("app", APP), ("both", BOTH)):
        for n in names:
            n = n.strip()
            if n and n.lower() not in seen:
                seen[n.lower()] = label
                yield_row = {"id": f"name:{n.lower().replace(' ', '_')}", "name": n, "label": label}
                with open(os.path.join(a.out, "names.jsonl"), "a" if len(seen) > 1 else "w") as f:
                    f.write(json.dumps(yield_row) + "\n")
    with open(os.path.join(a.out, "offtask.jsonl"), "w") as f:
        for i, (q, expect) in enumerate(OFFTASK):
            f.write(json.dumps({"id": f"off:{i:03d}", "request": q, "expect": expect}) + "\n")
    print(json.dumps({"names": len(seen), "offtask": len(OFFTASK), **{k: sum(1 for v in seen.values() if v == k) for k in ("website", "app", "both")}}))


if __name__ == "__main__":
    main()
