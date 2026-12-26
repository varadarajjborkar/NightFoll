import AppKit
import Foundation

/// An installed or running application.
struct AppInfo: Hashable, Sendable {
    var name: String
    var bundleID: String?
    var url: URL?
    var pid: pid_t?
    var running: Bool { pid != nil }
}

/// Text normalization and fuzzy scoring, exposed for unit tests.
public enum Fuzzy {
    public static func normalize(_ s: String) -> String {
        var t = s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil).lowercased()
        t = t.replacingOccurrences(of: ".app", with: "")
        t = t.replacingOccurrences(of: "&", with: " and ")
        let allowed = CharacterSet.alphanumerics.union(.whitespaces)
        t = String(t.unicodeScalars.map { allowed.contains($0) ? Character($0) : " " })
        var tokens = t.split(separator: " ").map(String.init)
        while let f = tokens.first, ["the", "my", "app", "application"].contains(f), tokens.count > 1 { tokens.removeFirst() }
        while let l = tokens.last, ["app", "application"].contains(l), tokens.count > 1 { tokens.removeLast() }
        return tokens.joined(separator: " ")
    }

    public static func squash(_ s: String) -> String { normalize(s).replacingOccurrences(of: " ", with: "") }

    public static func jaroWinkler(_ a: String, _ b: String) -> Double {
        let s1 = Array(a), s2 = Array(b)
        if s1.isEmpty || s2.isEmpty { return s1.isEmpty && s2.isEmpty ? 1 : 0 }
        if s1 == s2 { return 1 }
        let window = max(0, max(s1.count, s2.count) / 2 - 1)
        var m1 = [Bool](repeating: false, count: s1.count), m2 = [Bool](repeating: false, count: s2.count)
        var matches = 0
        for i in 0..<s1.count {
            let lo = max(0, i - window), hi = min(s2.count - 1, i + window)
            if lo > hi { continue }
            for j in lo...hi where !m2[j] && s1[i] == s2[j] {
                m1[i] = true; m2[j] = true; matches += 1; break
            }
        }
        if matches == 0 { return 0 }
        var k = 0, trans = 0
        for i in 0..<s1.count where m1[i] {
            while !m2[k] { k += 1 }
            if s1[i] != s2[k] { trans += 1 }
            k += 1
        }
        let m = Double(matches)
        let jaro = (m / Double(s1.count) + m / Double(s2.count) + (m - Double(trans) / 2) / m) / 3
        var prefix = 0
        for i in 0..<min(4, min(s1.count, s2.count)) where s1[i] == s2[i] { prefix += 1 }
        return jaro + Double(prefix) * 0.1 * (1 - jaro)
    }
}

/// Resolves spoken app names ("chrome", "settings", "vs code") to real apps.
public enum AppAliases {
    /// spoken form (normalized) -> canonical app name or bundle id
    static let table: [String: String] = [
        "chrome": "Google Chrome", "google": "Google Chrome", "google chrome": "Google Chrome", "chromium": "Chromium",
        "settings": "System Settings", "system settings": "System Settings", "system preferences": "System Settings",
        "preferences": "System Settings", "setting": "System Settings", "mac settings": "System Settings",
        "vs code": "Visual Studio Code", "vscode": "Visual Studio Code", "code": "Visual Studio Code",
        "visual studio": "Visual Studio Code",
        "camera": "Photo Booth", "webcam": "Photo Booth", "photobooth": "Photo Booth",
        "calc": "Calculator", "calculator": "Calculator",
        "terminal": "Terminal", "shell": "Terminal", "command line": "Terminal", "console": "Console",
        "word": "Microsoft Word", "excel": "Microsoft Excel", "powerpoint": "Microsoft PowerPoint", "ppt": "Microsoft PowerPoint",
        "outlook": "Microsoft Outlook", "teams": "Microsoft Teams", "onenote": "Microsoft OneNote",
        "edge": "Microsoft Edge", "ms edge": "Microsoft Edge",
        "ff": "Firefox", "fire fox": "Firefox", "brave": "Brave Browser", "brave browser": "Brave Browser",
        "imessage": "Messages", "messages": "Messages", "text messages": "Messages", "sms": "Messages",
        "notes": "Notes", "note": "Notes", "reminders": "Reminders", "calendar": "Calendar", "cal": "Calendar",
        "mail": "Mail", "email": "Mail", "e mail": "Mail",
        "music": "Music", "apple music": "Music", "itunes": "Music",
        "app store": "App Store", "store": "App Store",
        "activity monitor": "Activity Monitor", "task manager": "Activity Monitor",
        "disk utility": "Disk Utility", "keychain": "Keychain Access", "keychain access": "Keychain Access",
        "finder": "Finder", "files": "Finder", "file manager": "Finder", "explorer": "Finder",
        "preview": "Preview", "photos": "Photos", "facetime": "FaceTime", "face time": "FaceTime",
        "quicktime": "QuickTime Player", "quick time": "QuickTime Player", "quicktime player": "QuickTime Player",
        "textedit": "TextEdit", "text edit": "TextEdit", "notepad": "TextEdit",
        "whatsapp": "WhatsApp", "whats app": "WhatsApp", "whats": "WhatsApp", "watsapp": "WhatsApp", "what's app": "WhatsApp",
        "telegram": "Telegram", "discord": "Discord", "slack": "Slack", "zoom": "zoom.us", "zoom us": "zoom.us",
        "spotify": "Spotify", "vlc": "VLC", "obs": "OBS", "chat gpt": "ChatGPT", "chatgpt": "ChatGPT",
        "claude": "Claude", "cursor": "Cursor", "xcode": "Xcode", "x code": "Xcode",
        "shortcuts": "Shortcuts", "siri": "Siri", "maps": "Maps", "weather": "Weather", "clock": "Clock",
        "stocks": "Stocks", "podcasts": "Podcasts", "books": "Books", "news": "News", "tv": "TV",
        "contacts": "Contacts", "address book": "Contacts", "dictionary": "Dictionary", "voice memos": "Voice Memos",
        "screenshot": "Screenshot", "screen shot": "Screenshot", "stickies": "Stickies", "freeform": "Freeform",
        "script editor": "Script Editor", "automator": "Automator", "font book": "Font Book",
        "bluetooth": "Bluetooth File Exchange", "image capture": "Image Capture", "colorsync": "ColorSync Utility",
        "system information": "System Information", "about this mac": "System Information",
        "arc": "Arc", "safari": "Safari", "opera": "Opera", "vivaldi": "Vivaldi", "tor": "Tor Browser",
    ]

    public static func canonical(_ spoken: String) -> String? { table[Fuzzy.normalize(spoken)] }
}

enum AppResolver {
    private static let lock = NSLock()
    private nonisolated(unsafe) static var cache: (at: Date, apps: [AppInfo])?

    static let searchDirs: [String] = [
        "/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities",
        "/System/Cryptexes/App/System/Applications", "/System/Library/CoreServices", "/System/Library/CoreServices/Applications",
        NSHomeDirectory() + "/Applications",
    ]

    static func installed(refresh: Bool = false) -> [AppInfo] {
        lock.lock(); defer { lock.unlock() }
        if !refresh, let c = cache, Date().timeIntervalSince(c.at) < 60 { return c.apps }
        var apps: [AppInfo] = []
        let fm = FileManager.default
        func scan(_ dir: String, depth: Int) {
            guard let items = try? fm.contentsOfDirectory(atPath: dir) else { return }
            for item in items {
                let path = dir + "/" + item
                if item.hasSuffix(".app") {
                    let url = URL(fileURLWithPath: path)
                    let bundle = Bundle(url: url)
                    var name = (bundle?.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String)
                        ?? (bundle?.object(forInfoDictionaryKey: "CFBundleName") as? String)
                        ?? String(item.dropLast(4))
                    if name.isEmpty { name = String(item.dropLast(4)) }
                    apps.append(AppInfo(name: String(item.dropLast(4)), bundleID: bundle?.bundleIdentifier, url: url, pid: nil))
                    if name != String(item.dropLast(4)) {
                        apps.append(AppInfo(name: name, bundleID: bundle?.bundleIdentifier, url: url, pid: nil))
                    }
                } else if depth > 0, !item.hasPrefix("."), (try? fm.attributesOfItem(atPath: path)[.type] as? FileAttributeType) == .typeDirectory,
                          !item.hasSuffix(".framework"), !item.hasSuffix(".bundle") {
                    scan(path, depth: depth - 1)
                }
            }
        }
        // Browsers put the apps they make of web pages one folder down ("Chromium Apps.localized").
        for d in searchDirs { scan(d, depth: d == "/Applications" || d == NSHomeDirectory() + "/Applications" ? 2 : 0) }
        // An app that lives anywhere else is known to Spotlight.
        let have = Set(apps.compactMap { $0.url?.path })
        for p in Spotlight.paths("kMDItemContentType == 'com.apple.application-bundle'")
        where !have.contains(p) && Spotlight.isUserApp(p, home: NSHomeDirectory()) {
            apps.append(AppInfo(name: ((p as NSString).lastPathComponent as NSString).deletingPathExtension,
                                bundleID: Bundle(path: p)?.bundleIdentifier, url: URL(fileURLWithPath: p), pid: nil))
        }
        var seen = Set<String>()
        apps = apps.filter { seen.insert(($0.url?.path ?? "") + "|" + $0.name).inserted }
        cache = (Date(), apps)
        return apps
    }

    /// Running GUI apps, read fresh on every call. NSWorkspace.runningApplications is a cached
    /// list that a long-lived executor never saw updated (live demo 2026-12-20: Chrome opened,
    /// then "quit Chrome" said no such app is running), so the list is built from the process
    /// table and a new NSRunningApplication per pid, which LaunchServices fills in at creation.
    static func running() -> [AppInfo] {
        freshRunning().compactMap { app in
            guard app.activationPolicy != .prohibited, let name = app.localizedName else { return nil }
            return AppInfo(name: name, bundleID: app.bundleIdentifier, url: app.bundleURL, pid: app.processIdentifier)
        }
    }

    /// Fresh NSRunningApplication objects for every process that LaunchServices knows as an app.
    static func freshRunning() -> [NSRunningApplication] {
        let n = proc_listallpids(nil, 0)
        guard n > 0 else { return NSWorkspace.shared.runningApplications }
        var pids = [pid_t](repeating: 0, count: Int(n) + 64)
        let got = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
        guard got > 0 else { return NSWorkspace.shared.runningApplications }
        return pids.prefix(Int(got)).compactMap { pid in
            pid > 0 ? NSRunningApplication(processIdentifier: pid) : nil
        }
    }

    /// The app in front, read fresh (NSWorkspace.frontmostApplication is cached like the list).
    static func frontmost() -> NSRunningApplication? {
        freshRunning().first { $0.isActive && $0.activationPolicy != .prohibited }
    }

    /// Running apps with this bundle identifier, read fresh.
    static func fresh(bundleID id: String) -> [NSRunningApplication] {
        freshRunning().filter { $0.bundleIdentifier == id }
    }

    /// Whether the app is in front now, from a fresh object for its pid.
    static func isActive(_ app: NSRunningApplication) -> Bool {
        NSRunningApplication(processIdentifier: app.processIdentifier)?.isActive ?? false
    }

    /// True while the process exists (kill with signal 0 only checks).
    static func alive(_ pid: pid_t) -> Bool { kill(pid, 0) == 0 || errno == EPERM }

    struct Scored { var app: AppInfo; var score: Double }

    /// Bundle identifiers of system helpers that have no window the user means by a spoken name.
    static let systemBackgroundIDs: Set<String> = [
        "com.apple.systemuiserver", "com.apple.loginwindow", "com.apple.dock", "com.apple.windowserver",
        "com.apple.notificationcenterui", "com.apple.controlcenter", "com.apple.coreservices.uiagent",
        "com.apple.universalaccessd", "com.apple.talagent", "com.apple.wallpaper.agent",
        "com.apple.spotlight", "com.apple.accessibility.universalaccessauthwarn",
    ]

    /// A background helper (UI agent, login window, Dock) rather than an app: by identifier, by the
    /// bundle's own background-only flags, or a name that ends in a daemon suffix under CoreServices.
    static func isSystemBackground(_ c: AppInfo) -> Bool {
        if let id = c.bundleID?.lowercased(), systemBackgroundIDs.contains(id) { return true }
        let n = c.name.lowercased()
        if ["systemuiserver", "loginwindow", "windowserver"].contains(n) { return true }
        guard let url = c.url, url.path.hasPrefix("/System/Library/CoreServices") else { return false }
        let b = Bundle(url: url)
        let flag = { (k: String) -> Bool in
            (b?.object(forInfoDictionaryKey: k) as? Bool) ?? ((b?.object(forInfoDictionaryKey: k) as? String) == "1")
        }
        return flag("LSBackgroundOnly") || flag("LSUIElement")
    }

    static func score(query q: String, candidate: AppInfo, aliasTarget: String?) -> Double {
        let qn = Fuzzy.normalize(q), qs = Fuzzy.squash(q)
        let nn = Fuzzy.normalize(candidate.name), ns = Fuzzy.squash(candidate.name)
        if qn.isEmpty || nn.isEmpty { return 0 }
        if let bid = candidate.bundleID?.lowercased(), bid == q.lowercased() { return 1.0 }
        if qn == nn || qs == ns { return 1.0 }
        // Background system processes are never a fuzzy answer: "open one server" brought
        // SystemUIServer to the front in the 2026-12-20 demo. Only their exact name finds them.
        if isSystemBackground(candidate) { return 0 }
        if let a = aliasTarget {
            let an = Fuzzy.normalize(a)
            if an == nn { return 0.99 }
        }
        let qt = qn.split(separator: " ").map(String.init), nt = nn.split(separator: " ").map(String.init)
        // One or two letters name nothing by prefix: a bare "X" is not Xcode (2026-12-21 demo). Only an
        // exact name, bundle id or alias above finds an app by so short a query.
        if qs.count < 3 { return 0 }
        if ns.hasPrefix(qs) { return 0.86 + 0.12 * Double(qs.count) / Double(ns.count) }
        if qt.allSatisfy({ t in nt.contains { $0.hasPrefix(t) } }) {
            return 0.78 + 0.1 * Double(qs.count) / Double(ns.count)
        }
        if qs.count >= 4, ns.contains(qs) { return 0.72 + 0.1 * Double(qs.count) / Double(ns.count) }
        if SoundKey.near(q, candidate.name) { return 0.8 }
        // One spoken word may near-match one word of a longer name ("Photoshp" to "Adobe Photoshop"), but a
        // two-word name never matches one word of another ("Control Center" is not "Mission Control").
        let jw = max(Fuzzy.jaroWinkler(qs, ns), qt.count == 1 ? (nt.map { Fuzzy.jaroWinkler(qs, $0) }.max() ?? 0) : 0)
        if jw >= 0.88 { return 0.5 + 0.2 * jw }
        return 0
    }

    /// Picks the best app for a spoken name. `runningOnly` restricts to running apps.
    static func resolve(_ query: String, runningOnly: Bool = false, in pool: [AppInfo]? = nil) throws -> AppInfo {
        var q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        // "Comment Browser", "the Comet browser": a browser is found by its browser name, which
        // tolerates the speech model's near misses and prefers the one on screen.
        if pool == nil, Fuzzy.normalize(q).split(separator: " ").last == "browser", let b = BrowserKit.named(q) { q = b.name }
        guard !q.isEmpty else { throw ToolFailure(.failed, "empty application name") }
        let alias = AppAliases.canonical(q)
        let run = running()
        let candidates: [AppInfo]
        if let pool { candidates = pool } else if runningOnly { candidates = run } else {
            var merged = run
            let runURLs = Set(run.compactMap { $0.url?.path })
            merged += installed().filter { !runURLs.contains($0.url?.path ?? "") }
            candidates = merged
        }
        let runURLSet = Set(run.compactMap { $0.url?.path })
        var scored: [Scored] = candidates.map { c in
            var s = score(query: q, candidate: c, aliasTarget: alias)
            if s > 0, c.running || runURLSet.contains(c.url?.path ?? "") { s += 0.02 }
            if s > 0, (c.url?.path ?? "").hasPrefix("/Applications/") { s += 0.005 }
            return Scored(app: c, score: s)
        }.filter { $0.score > 0 }
        scored.sort { a, b in
            a.score != b.score ? a.score > b.score : a.app.name.count < b.app.name.count
        }
        guard let top = scored.first else {
            let known = (runningOnly ? run : installed()).map(\.name)
            let near = known.map { ($0, Fuzzy.jaroWinkler(Fuzzy.squash(q), Fuzzy.squash($0))) }
                .sorted { $0.1 > $1.1 }.prefix(3).map(\.0)
            throw ToolFailure(.notFound, "no \(runningOnly ? "running " : "")application matches '\(q)'",
                              extra: ["suggestions": .strings(Array(near))])
        }
        // Distinct apps (by bundle path) scoring within 0.01 of the top are ambiguous unless the top is exact.
        let rivals = scored.dropFirst().filter {
            ($0.app.url?.path ?? $0.app.name) != (top.app.url?.path ?? top.app.name) && top.score - $0.score < 0.01
        }
        if top.score < 0.97, !rivals.isEmpty {
            let names = ([top] + rivals.prefix(3)).map(\.app.name)
            throw ToolFailure(.ambiguous, "'\(q)' matches several apps: \(names.joined(separator: ", "))",
                              extra: ["candidates": .strings(names)])
        }
        // Fill in pid for running apps found through the installed list.
        var app = top.app
        if app.pid == nil, let r = run.first(where: { $0.url?.path == app.url?.path && app.url != nil }) { app.pid = r.pid }
        return app
    }

    static func runningApp(_ info: AppInfo) -> NSRunningApplication? {
        if let pid = info.pid { return NSRunningApplication(processIdentifier: pid) }
        if let id = info.bundleID { return fresh(bundleID: id).first }
        return nil
    }
}
