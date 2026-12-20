"""Vocabulary pools of the planner v3 builders. Every pool is a `Vocab`: about a quarter of its items is held out for the eval split,
so an eval row never uses an app, site, name, wrapper or frame that a train row can use."""

from __future__ import annotations

from common import Vocab

# ---------------------------------------------------------------- apps (spoken form is also the argument: "as the user said it")

MAC_APPS = Vocab("mac_apps", ["Chrome", "Safari", "Spotify", "Slack", "WhatsApp", "Notes", "Messages", "Mail", "Calendar", "Terminal", "Finder", "Preview",
                              "Photos", "Music", "Maps", "Reminders", "TextEdit", "App Store", "Zoom", "Notion", "Discord", "Telegram", "Firefox", "Figma",
                              "Obsidian", "Xcode", "Postman", "Docker", "Teams", "Word", "Excel", "PowerPoint", "Pages", "Numbers", "Keynote", "Calculator",
                              "Activity Monitor", "Photo Booth", "FaceTime", "Books", "Podcasts", "Stocks", "Brave", "Arc", "Cursor", "Comet", "VLC", "Anki",
                              "Canva", "Trello", "Linear", "Signal", "Skype", "Dropbox", "Instagram", "Netflix", "Kindle", "Pocket", "Bear", "Things",
                              "Alfred", "Raycast", "Warp", "iTerm", "Sublime Text", "PyCharm", "Android Studio", "Blender", "GarageBand", "iMovie"], 0.25)
WIN_APPS = Vocab("win_apps", ["Edge", "Chrome", "File Explorer", "Notepad", "Calculator", "Paint", "Task Manager", "Word", "Excel", "PowerPoint", "Outlook",
                              "Teams", "Spotify", "Slack", "WhatsApp", "VLC", "Zoom", "Discord", "Photos", "Clock", "Snipping Tool", "Firefox", "OneNote",
                              "Sticky Notes", "Telegram", "Notion", "Figma", "Brave", "Cursor", "Postman", "Docker", "Steam", "OBS", "Terminal", "Camera",
                              "Movies and TV", "Skype", "Dropbox", "Obsidian", "7-Zip", "Audacity", "GIMP"], 0.25)
# Names that exist nowhere: the target passes them through exactly as said, never a real app in their place.
MADE_UP = Vocab("made_up_apps", ["Zaptalk", "Flowmate", "Nimbus", "Quillpad", "Taskly", "Orbitly", "Pixelforge", "Mintnote", "Vexa", "Lumio", "Brightdesk", "Kiwi Notes",
                                 "Paperplane", "Snapwave", "Cobalt", "Driftly", "Tidepool", "Hexchat Pro", "Moonbeam", "Sparkdock", "Plumbline", "Ember Mail",
                                 "Quasar", "Foldr", "Nudge", "Wavelet", "Gridlock", "Bluefin", "Marmalade", "Tracewell"], 0.25)

# Speech-to-text slips: canonical name (what the host knows, or the app that is listed) -> what the recogniser writes.
STT = {
    "Visual Studio Code": Vocab("stt_vscode", ["VS Xcode", "VS Codex", "Vee es code", "BS code", "VS cord", "Vis code", "VS coat", "VSCode", "V S code"], 0.3),
    "WhatsApp": Vocab("stt_whatsapp", ["Whatsapp", "What's app", "Watsapp", "Whats up", "Watts app", "Whatsapp messenger"], 0.3),
    "Chrome": Vocab("stt_chrome", ["Crome", "Chrom", "Krome", "Chrome's", "Chroam", "Croam"], 0.3),
    "Spotify": Vocab("stt_spotify", ["Spotifi", "Spotty fy", "Spot if I", "Spotifay", "Spotifye"], 0.3),
    "Slack": Vocab("stt_slack", ["Slak", "Slac", "Slack's", "Slaack", "Flack"], 0.3),
    "Safari": Vocab("stt_safari", ["Sofari", "Safarry", "Saffari", "Safari's", "Sufari"], 0.3),
    "Terminal": Vocab("stt_terminal", ["Terminol", "Turminal", "Termnal", "The terminals", "Terminall"], 0.3),
    "Discord": Vocab("stt_discord", ["Discourd", "Disk cord", "Discored", "Dis cord", "Discard"], 0.3),
    "Telegram": Vocab("stt_telegram", ["Tele gram", "Telegrahm", "Tell a gram", "Telegramm"], 0.3),
    "Notion": Vocab("stt_notion", ["Nosion", "Notion's", "Noshun", "No shun", "Notions"], 0.3),
    "Calendar": Vocab("stt_calendar", ["Calender", "Callendar", "Calandar", "Calenders"], 0.3),
    "App Store": Vocab("stt_appstore", ["Ap store", "Apps store", "Up store", "App stor", "The app stores"], 0.3),
    "Firefox": Vocab("stt_firefox", ["Fire fox", "Firefocks", "Firefax", "Fire folks"], 0.3),
    "Excel": Vocab("stt_excel", ["Exel", "X L", "Excell", "Excel's", "Ex sell"], 0.3),
    "Figma": Vocab("stt_figma", ["Figmah", "Fig ma", "Figmaa", "Figma's"], 0.3),
    "Postman": Vocab("stt_postman", ["Post man", "Postmen", "Postmam", "Poss man"], 0.3),
}
# What the app list shows for a canonical name when the speaker said a short form.
LISTED_NAME = {"Chrome": "Google Chrome"}

# ---------------------------------------------------------------- browsers and sites

MAC_BROWSERS = Vocab("mac_browsers", ["Safari", "Chrome", "Firefox", "Arc", "Brave", "Comet", "Opera", "Vivaldi", "Edge", "Zen", "Orion"], 0.25)
WIN_BROWSERS = Vocab("win_browsers", ["Edge", "Chrome", "Firefox", "Brave", "Opera", "Comet", "Vivaldi", "Arc"], 0.25)
# spoken, domain, search host (None when the site has no own search url)
SITES = Vocab("sites", [
    "reddit|reddit.com", "youtube|youtube.com", "instagram|instagram.com", "github|github.com", "facebook|facebook.com", "twitter|x.com", "linkedin|linkedin.com",
    "amazon|amazon.in", "netflix|netflix.com", "wikipedia|wikipedia.org", "gmail|mail.google.com", "google|google.com", "flipkart|flipkart.com",
    "stack overflow|stackoverflow.com", "hacker news|news.ycombinator.com", "twitch|twitch.tv", "pinterest|pinterest.com", "quora|quora.com", "medium|medium.com",
    "zomato|zomato.com", "swiggy|swiggy.com", "irctc|irctc.co.in", "hotstar|hotstar.com", "naukri|naukri.com", "paytm|paytm.com", "bookmyshow|bookmyshow.com",
    "cricbuzz|cricbuzz.com", "espn cricinfo|espncricinfo.com", "chat gpt|chatgpt.com", "whatsapp web|web.whatsapp.com", "google drive|drive.google.com",
    "google maps|maps.google.com", "google docs|docs.google.com", "outlook|outlook.com", "discord|discord.com", "spotify|open.spotify.com", "tinder|tinder.com",
    "myntra|myntra.com", "ndtv|ndtv.com", "the hindu|thehindu.com", "coursera|coursera.org", "leetcode|leetcode.com", "kaggle|kaggle.com",
    "hugging face|huggingface.co", "arxiv|arxiv.org", "imdb|imdb.com", "ebay|ebay.com", "etsy|etsy.com", "airbnb|airbnb.com"], 0.25)
# Pages with no address the model can be sure of: DuckDuckGo "go to the first result" (prompt v3 rule).
PAGES = Vocab("pages", ["the anthropic pricing page", "the python download page", "the rust book", "the nasa photo of the day", "the hdfc netbanking login",
                        "the visual studio code download page", "the docker install guide", "the pytorch installation page", "the ubuntu download page",
                        "the zoom sign in page", "the ncert books page", "the gate exam syllabus", "the apple support page for airpods", "the numpy docs",
                        "the kubernetes tutorial", "the mdn flexbox guide", "the node js downloads", "the aadhaar update page", "the passport seva site",
                        "the iit madras website", "the weather in pune", "the lex fridman podcast page", "the linux kernel archive", "the golang tour"], 0.25)
SEARCHES = Vocab("searches", ["lofi beats", "best pizza near me", "cheap flights to goa", "how to tie a tie", "python list comprehension", "iphone 17 price",
                              "indian railways timetable", "dosa recipe", "ipl score today", "laptop deals", "nearest petrol pump", "udemy machine learning course",
                              "rust ownership explained", "weather tomorrow", "bangalore traffic", "paneer tikka recipe", "mac keyboard shortcuts", "gate preparation books",
                              "kubernetes cheat sheet", "jazz piano", "yoga for back pain", "diwali sale offers", "free online courses", "rcb match highlights"], 0.25)
TAB_WORDS = Vocab("tab_words", ["instagram", "reddit", "youtube", "github", "gmail", "docs", "calendar", "stack overflow", "linkedin", "notion", "figma", "netflix",
                                "amazon", "spotify", "twitter", "facebook", "whatsapp", "drive", "maps", "jira", "wikipedia", "zoom", "chatgpt", "flipkart", "hotstar",
                                "irctc", "cricbuzz", "medium", "pinterest", "quora"], 0.25)

# ---------------------------------------------------------------- people and messages

NAMES = Vocab("names", ["Vaibhav", "Priya", "Rahul", "Ananya", "Shrikanthan", "Ragunathan", "Kartikeyan", "Harshvardan", "Arjun", "Meera", "Sanjay", "Divya", "Karthik",
                        "Aditi", "Rohan", "Neha", "Siddharth", "Pooja", "Amit", "Kavya", "Mom", "Dad", "Ravi", "Sneha", "Vikram", "Lakshmi", "Nikhil", "Isha",
                        "Gaurav", "Tanvi", "Manoj", "Swati", "Deepak", "Rhea", "Harish", "Bhavna", "Yash", "Mansi", "Tushar", "Jayant"], 0.25)
MSG_APPS = Vocab("msg_apps", ["WhatsApp", "Messages", "Slack", "Telegram", "Discord", "Signal", "Teams", "Messenger"], 0.25)
# Messages: contiguous spans, some contain "send", a few profanity (typed exactly as said).
MESSAGES = Vocab("messages", [
    "I'll be late", "on my way", "see you at five", "can you send me the notes", "please send the report by tonight", "thanks, got it", "happy birthday",
    "call me when you are free", "I am running ten minutes behind", "did you send the invoice", "let's meet tomorrow at noon", "ok", "sounds good to me",
    "I will send it in the evening", "send me your address", "what time is the meeting", "the build is green", "lunch at one?", "good morning", "good night",
    "I reached home", "can we talk later", "happy diwali to you and your family", "don't forget to send the form", "send me the link", "where are you",
    "what the fuck is going on", "this is bullshit, fix it", "damn it, I missed the bus", "I'm so fucking tired", "hey how are you", "hey there, how are you doing",
    "I'm stuck in traffic", "the meeting got moved to three", "please send me the slides", "I can't send you the file right now", "will send it after dinner",
    "are you coming to the party", "I'll text you when I land", "need a ride to the airport", "send help", "congratulations on the new job", "no worries",
    "tell her I said hello", "the keys are on the table", "I'm sending the money now", "pick up some milk on the way", "that was hilarious",
    "can you review my pull request", "the deadline is friday", "standup in five minutes", "I'll join in a minute", "thank you so much", "send me a reminder at nine"], 0.25)
EMOJIS = Vocab("emojis", ["thumbs up", "heart", "laughing", "fire", "clap", "crying", "pray", "party popper", "eyes", "smile", "100", "wow", "check mark", "sad", "angry"], 0.25)

# ---------------------------------------------------------------- speech wrappers (how people lead into a command)

WRAP = Vocab("wrap", ["{c}", "could you {c}", "could you please {c}", "could you please {c} for me", "can you {c}", "please {c}", "i want you to {c}", "i wanted you to {c}",
                      "go ahead and {c}", "just {c}", "would you {c}", "hey {c}", "i'd like you to {c}", "okay now {c}", "now {c}", "and also {c}", "also could you {c}",
                      "sorry, could you {c}", "so {c}", "then {c}", "can you just {c}", "can you {c} real quick", "i need you to {c}", "will you {c}", "{c} please",
                      "{c} for me", "{c} now", "{c} right now", "{c} if you can", "let's {c}", "alright, {c}", "okay so {c}", "yo {c}", "hey nightfoll, {c}",
                      "nightfoll, {c}", "can you {c}, thanks"], 0.25)
WRAP_IN = Vocab("wrap_in", ["kindly {c}", "do one thing, {c}", "please do the needful and {c}", "{c} na", "{c} only", "{c} once", "{c} yaar", "just {c} no",
                            "can you {c} please sir", "you {c} quickly", "i am telling you, {c}", "{c} ji", "kindly {c} for me", "please {c} immediately",
                            "do {c} please", "can you please do one thing and {c}", "{c} fast", "{c} once please", "one request, {c}", "{c} only please"], 0.3)


def wrap(rng, core: str, mode: str, indian: bool = False) -> str:
    pool = WRAP_IN if indian else WRAP
    return pool.pick(rng, mode).format(c=core)
