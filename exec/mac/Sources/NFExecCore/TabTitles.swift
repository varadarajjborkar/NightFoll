import Foundation

/// Tab titles as a person says them. Browsers decorate the title they report: Chromium builds add
/// " - Memory usage - 231 MB", others add "Audio playing" or a recording note. The decoration is
/// not part of the page's name, so it is dropped before matching and before the title is reported.
enum TabTitles {
    private static let separators = [" - ", " \u{2013} ", " \u{2014} ", " | ", " \u{2022} ", " \u{00B7} "]

    /// A trailing piece that describes the tab's state, not its page.
    static func isDecoration(_ segment: String) -> Bool {
        let s = segment.trimmingCharacters(in: .whitespaces).lowercased()
        if s.isEmpty { return true }
        // "231 MB", "1.2 GB", "980 KB"
        let size = s.range(of: #"^[0-9][0-9.,]*\s?(kb|mb|gb|tb|kib|mib|gib)$"#, options: .regularExpression) != nil
        if size { return true }
        let words = ["memory usage", "high memory usage", "audio playing", "playing audio", "muted", "camera recording",
                     "microphone recording", "sharing your screen", "sharing this tab", "using bluetooth",
                     "using usb", "using serial", "vr playing", "picture in picture", "pip", "pinned", "not responding",
                     "crashed"]
        return words.contains { s == $0 || s.hasPrefix($0 + " ") }
    }

    /// The title without trailing state decorations. A title that is only decoration becomes empty.
    static func clean(_ title: String) -> String {
        var t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        var changed = true
        while changed {
            changed = false
            var cut: String.Index?
            for sep in separators {
                if let r = t.range(of: sep, options: .backwards), cut == nil || r.lowerBound > cut! { cut = r.lowerBound }
            }
            if let c = cut {
                let tail = t[c...].drop { " -\u{2013}\u{2014}|\u{2022}\u{00B7}".contains($0) }
                if isDecoration(String(tail)) { t = String(t[..<c]).trimmingCharacters(in: .whitespaces); changed = true }
            }
        }
        return t
    }

    /// Letters and digits only, lower case, no spaces: "chat GPT" and "ChatGPT" give the same key.
    static func key(_ s: String) -> String { Fuzzy.squash(clean(s)) }

    /// What a new, empty tab is called in browsers (an empty title in some, the page name in others).
    static let blankTitles: Set<String> = ["newtab", "newtabpage", "newwindow", "untitled", "startpage", "start", "home", "homepage",
                                           "favorites", "topsites", "speeddial", "blank", "aboutblank", "emptytab", "newprivatetab",
                                           "newprivatewindow", "nuevapestana", "nouvelonglet", "neuertab"]

    static func isBlankPage(title: String, url: String, browserName: String? = nil) -> Bool {
        let u = url.lowercased()
        if ["about:blank", "about:newtab", "about:home", "about:start"].contains(u) { return true }
        if let r = u.range(of: "://"), !u.hasPrefix("http"), !u.hasPrefix("file") {
            let rest = u[r.upperBound...]
            let marks = ["newtab", "new-tab", "new_tab", "start", "home", "topsites", "favorites", "ntp"]
            if marks.contains(where: { rest.hasPrefix($0) }) { return true }
        }
        let k = key(title)
        if k.isEmpty || blankTitles.contains(k) { return true }
        // Some browsers name the empty page after themselves.
        if let b = browserName, k == Fuzzy.squash(b), !u.hasPrefix("http") { return true }
        return false
    }

    /// True when the spoken words name a blank tab ("new tab", "the empty tab", "start page").
    static func spokenBlank(_ spoken: String) -> Bool {
        let k = Fuzzy.squash(spoken)
        return blankTitles.contains(k) || k == "emptytab" || k == "blanktab" || k == "newtab" || k == "newpage" || k == "blankpage"
    }

    /// Whether `tab` is what the spoken text names: a space and case insensitive match on the cleaned title or
    /// the address, a blank tab for "new tab", and a spoken address without its ending ("instagram dot com").
    static func matches(title: String, url: String, spoken: String, browserName: String? = nil) -> Bool {
        var forms = [Fuzzy.squash(clean(spoken))]
        var q = spoken.lowercased().replacingOccurrences(of: " dot ", with: ".")
        for tld in [".com", ".org", ".net", ".in", ".io", ".co", ".app"] where q.hasSuffix(tld) {
            q = String(q.dropLast(tld.count)); forms.append(Fuzzy.squash(q))
        }
        forms = forms.filter { !$0.isEmpty }
        let tk = key(title)
        if forms.contains(where: { tk.contains($0) }) { return true }
        let raw = Fuzzy.squash(spoken)
        if !raw.isEmpty, raw.count >= 4, !url.isEmpty, Fuzzy.squash(url).contains(raw) { return true }
        if spokenBlank(spoken), isBlankPage(title: title, url: url, browserName: browserName) { return true }
        return false
    }
}
