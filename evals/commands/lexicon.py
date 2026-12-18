"""Word pools shared by the command-suite generator and the scorer alias table.

Each app has a canonical name (what the expected tool call carries), spoken
variants (how a person says it), and ASR variants (plausible recogniser errors).
The generator writes every variant into aliases.json so the scorer can map a
model's output back to the canonical name.
"""

import hashlib

# canonical: (platforms, [spoken variants, first is the standard one], [asr error variants])
APPS = {
    "Safari": ("macos", ["safari"], ["safaree", "safari browser"]),
    "Google Chrome": ("both", ["chrome", "google chrome", "chrome browser"], ["crome", "chrom", "google crome", "chrome browsers"]),
    "Firefox": ("both", ["firefox", "mozilla firefox"], ["fire fox", "firefix"]),
    "Microsoft Edge": ("both", ["edge", "microsoft edge"], ["h edge"]),
    "Slack": ("both", ["slack"], ["slak", "slick"]),
    "Spotify": ("both", ["spotify"], ["spotty fy", "spot a fy"]),
    "Zoom": ("both", ["zoom"], ["zoomm", "zoom us"]),
    "Visual Studio Code": ("both", ["vs code", "visual studio code", "vscode", "code"], ["vs good", "vs cold", "visual studio coat"]),
    "Terminal": ("macos", ["terminal"], ["terminals"]),
    "iTerm": ("macos", ["iterm", "i term"], ["i turn"]),
    "Notes": ("macos", ["notes", "the notes app"], ["nodes"]),
    "Messages": ("macos", ["messages", "imessage"], ["message es"]),
    "Mail": ("macos", ["mail", "the mail app"], ["male"]),
    "Calendar": ("both", ["calendar"], ["calender"]),
    "Finder": ("macos", ["finder"], ["finders", "fine her"]),
    "Photos": ("both", ["photos", "the photos app"], ["photo's"]),
    "Preview": ("macos", ["preview"], ["pre view"]),
    "Music": ("macos", ["music", "apple music"], ["muse sick"]),
    "Maps": ("macos", ["maps"], ["map"]),
    "Notion": ("both", ["notion"], ["motion", "nosion"]),
    "Discord": ("both", ["discord"], ["this cord", "discorded"]),
    "WhatsApp": ("both", ["whatsapp", "whats app"], ["what's up", "watsapp", "what sap"]),
    "Telegram": ("both", ["telegram"], ["tele gram"]),
    "Microsoft Word": ("both", ["word", "microsoft word", "ms word"], ["ward"]),
    "Microsoft Excel": ("both", ["excel", "microsoft excel", "ms excel"], ["accel"]),
    "Microsoft PowerPoint": ("both", ["powerpoint", "power point", "ms powerpoint"], ["power pint"]),
    "Pages": ("macos", ["pages"], ["page's"]),
    "Numbers": ("macos", ["numbers"], ["number"]),
    "Keynote": ("macos", ["keynote"], ["key note"]),
    "Xcode": ("macos", ["xcode", "x code"], ["ex code", "x coat"]),
    "Postman": ("both", ["postman"], ["post man"]),
    "Figma": ("both", ["figma"], ["figmah", "fig ma"]),
    "Obsidian": ("both", ["obsidian"], ["obsidium"]),
    "VLC": ("both", ["vlc", "vlc player"], ["v l see"]),
    "Activity Monitor": ("macos", ["activity monitor"], ["activity monitors"]),
    "Calculator": ("both", ["calculator", "calc"], ["calculate her"]),
    "Reminders": ("macos", ["reminders"], ["reminder"]),
    "FaceTime": ("macos", ["facetime", "face time"], ["face tine"]),
    "TextEdit": ("macos", ["textedit", "text edit"], ["text at it"]),
    "Docker": ("both", ["docker", "docker desktop"], ["dock her"]),
    "PyCharm": ("both", ["pycharm", "py charm"], ["pie charm"]),
    "Android Studio": ("both", ["android studio"], ["android studios"]),
    "Microsoft Teams": ("both", ["teams", "microsoft teams", "ms teams"], ["teens"]),
    "Microsoft Outlook": ("both", ["outlook", "microsoft outlook"], ["out look"]),
    "OBS Studio": ("both", ["obs", "obs studio"], ["o b s studio"]),
    "Steam": ("both", ["steam"], ["steem"]),
    "Adobe Photoshop": ("both", ["photoshop", "adobe photoshop"], ["photo shop"]),
    "Adobe Acrobat": ("both", ["acrobat", "adobe acrobat", "acrobat reader"], ["acro bat"]),
    "Dropbox": ("both", ["dropbox", "drop box"], ["drop books"]),
    "Skype": ("both", ["skype"], ["skip"]),
    "Brave": ("both", ["brave", "brave browser"], ["brave browsers"]),
    "Arc": ("macos", ["arc browser", "arc"], ["ark"]),
    "Cursor": ("both", ["cursor"], ["curser"]),
    "Anki": ("both", ["anki"], ["ankey"]),
    "Books": ("macos", ["books", "apple books"], ["box"]),
    "Podcasts": ("macos", ["podcasts"], ["pod casts"]),
    "Photo Booth": ("macos", ["photo booth"], ["photo booths"]),
    "System Settings": ("macos", ["system settings"], ["system setting"]),
    "File Explorer": ("windows", ["file explorer", "explorer", "file manager"], ["files explorer"]),
    "Notepad": ("windows", ["notepad"], ["note pad"]),
    "Notepad++": ("windows", ["notepad plus plus", "notepad++"], ["note pad plus plus"]),
    "Command Prompt": ("windows", ["command prompt", "cmd"], ["command prom"]),
    "PowerShell": ("windows", ["powershell", "power shell"], ["power shall"]),
    "Windows Terminal": ("windows", ["windows terminal"], ["window terminal"]),
    "Task Manager": ("windows", ["task manager"], ["task managers"]),
    "Paint": ("windows", ["paint", "ms paint"], ["pain"]),
    "Snipping Tool": ("windows", ["snipping tool"], ["sniffing tool"]),
    "OneNote": ("windows", ["onenote", "one note"], ["one nut"]),
    "7-Zip": ("windows", ["seven zip", "7 zip"], ["seven zipp"]),
    "Clock": ("windows", ["clock", "alarms and clock"], ["clack"]),
    "Xbox": ("windows", ["xbox"], ["x box"]),
}


def app_platforms(canon):
    p = APPS[canon][0]
    return {"macos", "windows"} if p == "both" else {p}


def apps_for(platform):
    """Apps usable by a case on `platform` ('any' means the app exists on both)."""
    out = []
    for c in APPS:
        ps = app_platforms(c)
        if platform == "any":
            if ps == {"macos", "windows"}:
                out.append(c)
        elif platform in ps:
            out.append(c)
    return out


# Browsers used by tab and URL commands: canonical -> (platforms, spoken, asr)
BROWSERS = {
    "Google Chrome": ("both", ["chrome", "google chrome"], ["crome"]),
    "Safari": ("macos", ["safari"], ["safaree"]),
    "Firefox": ("both", ["firefox"], ["fire fox"]),
    "Microsoft Edge": ("both", ["edge", "microsoft edge"], ["h edge"]),
    "Brave": ("both", ["brave"], ["brave browsers"]),
}

# Sites: spoken name -> url the planner is expected to produce
SITES = {
    "youtube": "https://youtube.com",
    "gmail": "https://mail.google.com",
    "github": "https://github.com",
    "google": "https://google.com",
    "wikipedia": "https://wikipedia.org",
    "reddit": "https://reddit.com",
    "netflix": "https://netflix.com",
    "amazon": "https://amazon.com",
    "linkedin": "https://linkedin.com",
    "stack overflow": "https://stackoverflow.com",
    "google maps": "https://maps.google.com",
    "google drive": "https://drive.google.com",
    "hugging face": "https://huggingface.co",
    "arxiv": "https://arxiv.org",
    "hacker news": "https://news.ycombinator.com",
    "google calendar": "https://calendar.google.com",
}
DOMAINS = {
    "youtube dot com": "https://youtube.com",
    "github dot com": "https://github.com",
    "wikipedia dot org": "https://wikipedia.org",
    "nvidia dot com": "https://nvidia.com",
    "python dot org": "https://python.org",
    "openstreetmap dot org": "https://openstreetmap.org",
    "msrit dot edu": "https://msrit.edu",
    "news dot ycombinator dot com": "https://news.ycombinator.com",
    "example dot com": "https://example.com",
    "kaggle dot com": "https://kaggle.com",
    "pytorch dot org": "https://pytorch.org",
}

SEARCHES = [
    "cats videos", "weather in bangalore", "python tutorial", "best laptops under fifty thousand",
    "how to tie a tie", "llama cpp metal", "indian railways timetable", "cricket score",
    "rust async book", "machine learning roadmap", "nearest petrol pump", "mac keyboard shortcuts",
    "windows ten product key", "healthy dinner recipes", "flight to delhi", "gpu prices today",
]

PANES = {
    "bluetooth": ["bluetooth"], "wifi": ["wifi", "wi fi", "wireless"], "network": ["network", "internet"],
    "displays": ["display", "displays", "screen", "monitor"], "sound": ["sound", "audio"],
    "notifications": ["notification", "notifications"], "focus": ["focus", "do not disturb"],
    "battery": ["battery", "power"], "keyboard": ["keyboard"], "mouse": ["mouse"], "trackpad": ["trackpad", "touchpad"],
    "privacy": ["privacy", "privacy and security"], "privacy_camera": ["camera privacy", "camera permission", "camera permissions"],
    "privacy_microphone": ["microphone privacy", "microphone permission", "mic permissions"],
    "privacy_screen_recording": ["screen recording permission", "screen recording privacy"],
    "accessibility": ["accessibility"], "appearance": ["appearance", "theme"], "desktop_dock": ["dock", "desktop and dock"],
    "general": ["general"], "software_update": ["software update", "updates", "update"],
    "storage": ["storage", "disk space"], "users": ["users", "user accounts", "accounts"],
    "date_time": ["date and time", "time and date"], "language_region": ["language and region", "language"],
    "printers": ["printers", "printer", "printers and scanners"],
}
PANES_MAC_ONLY = {"desktop_dock", "trackpad"}
PANES_WIN_ONLY = set()

DEVICES = [
    ("AirPods", ["airpods", "my airpods", "air pods"]),
    ("speakers", ["speakers", "the speakers", "laptop speakers"]),
    ("headphones", ["headphones", "my headphones", "head phones"]),
    ("HDMI", ["hdmi", "the tv", "hdmi output"]),
    ("Bluetooth speaker", ["bluetooth speaker", "my bluetooth speaker"]),
    ("JBL Flip", ["jbl flip", "the jbl speaker"]),
    ("Sony WH-1000XM5", ["sony headphones", "my sony headphones"]),
    ("USB headset", ["usb headset", "the usb headset"]),
]

FILES = [
    ("~/Downloads/resume.pdf", ["resume dot pdf from downloads", "resume pdf in downloads"]),
    ("~/Documents/budget.xlsx", ["budget dot xlsx from documents", "the budget spreadsheet in documents"]),
    ("~/Desktop/notes.txt", ["notes dot txt on the desktop", "notes text file on desktop"]),
    ("~/Downloads/invoice.pdf", ["invoice dot pdf from downloads", "the invoice pdf in downloads"]),
    ("~/Documents/thesis.docx", ["thesis dot docx in documents", "my thesis document in documents"]),
    ("~/Pictures/trip.jpg", ["trip dot jpg from pictures", "the trip photo in pictures"]),
    ("~/Documents/syllabus.pdf", ["syllabus dot pdf in documents", "syllabus pdf from documents"]),
    ("~/Downloads/report.pdf", ["report dot pdf from downloads", "the report pdf in downloads"]),
]
FOLDERS = [
    ("~/Downloads", ["downloads", "the downloads folder", "my downloads"]),
    ("~/Documents", ["documents", "the documents folder", "my documents"]),
    ("~/Desktop", ["desktop folder", "the desktop folder"]),
    ("~/Pictures", ["pictures", "the pictures folder"]),
    ("~/Movies", ["movies folder", "the movies folder"]),
    ("~/Music", ["music folder", "my music folder"]),
]
QUERIES = [
    ("tax return", ["tax return", "my tax return"]),
    ("lecture notes", ["lecture notes"]),
    ("project proposal", ["project proposal"]),
    ("passport scan", ["passport scan"]),
    ("flight ticket", ["flight ticket", "my flight ticket"]),
    ("resume", ["resume", "my resume"]),
    ("invoice", ["invoice", "invoices"]),
    ("budget", ["budget"]),
    ("meeting minutes", ["meeting minutes"]),
    ("screenshot", ["screenshots"]),
    ("thesis", ["thesis"]),
    ("api keys", ["api keys"]),
]
TAB_TITLES = ["youtube", "gmail", "github", "inbox", "linkedin", "stack overflow", "docs", "pull request", "netflix",
              "google maps", "wikipedia", "calendar", "jira", "figma", "notion", "reddit", "amazon", "arxiv"]


def heldout(key: str) -> bool:
    """Deterministic 25 percent of slot values are reserved for the sealed test split."""
    return int(hashlib.sha256(("nf-heldout-v1:" + key).encode()).hexdigest(), 16) % 4 == 0


NUMBER_WORDS = {
    0: "zero", 1: "one", 2: "two", 3: "three", 4: "four", 5: "five", 6: "six", 7: "seven", 8: "eight", 9: "nine",
    10: "ten", 11: "eleven", 12: "twelve", 13: "thirteen", 14: "fourteen", 15: "fifteen", 16: "sixteen",
    17: "seventeen", 18: "eighteen", 19: "nineteen", 20: "twenty", 30: "thirty", 40: "forty", 50: "fifty",
    60: "sixty", 70: "seventy", 80: "eighty", 90: "ninety",
}


def num_words(n: int) -> str:
    if n == 100:
        return "a hundred"
    if n in NUMBER_WORDS:
        return NUMBER_WORDS[n]
    tens, ones = divmod(n, 10)
    return NUMBER_WORDS[tens * 10] + " " + NUMBER_WORDS[ones]


ORDINALS = {1: "first", 2: "second", 3: "third", 4: "fourth", 5: "fifth", 6: "sixth", 7: "seventh", 8: "eighth", 9: "ninth", 10: "tenth"}

FRONT_APPS = ["Google Chrome", "Safari", "Slack", "Visual Studio Code", "Spotify", "Zoom", "Firefox", "Microsoft Word", "Discord", "Notion"]
