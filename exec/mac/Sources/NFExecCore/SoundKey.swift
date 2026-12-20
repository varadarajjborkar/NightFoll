import Foundation

/// Swift port of the nf-fuzzy matcher (agent/crates/nf-fuzzy): speech-to-text hears "Comet" as
/// "Comment", so names are compared by sound key and a bounded edit distance, never loosely.
enum SoundKey {
    static func key(_ s: String) -> String {
        var t = String(s.lowercased().filter { $0.isLetter })
        for (a, b) in [("augh", "au"), ("ough", "ou"), ("igh", "i"), ("ee", "i"), ("oo", "u"), ("ph", "f"),
                       ("bh", "b"), ("dh", "d"), ("th", "t"), ("kh", "k"), ("gh", "g"), ("jh", "j"), ("sh", "s"),
                       ("ch", "c"), ("w", "v"), ("y", "i"), ("z", "j"), ("q", "k"), ("ck", "k")] {
            t = t.replacingOccurrences(of: a, with: b)
        }
        var out = ""
        for c in t where out.last != c { out.append(c) }
        return out
    }

    static func skeleton(_ k: String) -> String {
        var out = ""
        for (i, c) in k.enumerated() where (i == 0 || !"aeiou".contains(c)) && out.last != c { out.append(c) }
        return out
    }

    static func levenshtein(_ a: String, _ b: String) -> Int {
        let a = Array(a), b = Array(b)
        var prev = Array(0...b.count)
        for (i, ca) in a.enumerated() {
            var cur = [Int](repeating: i + 1, count: b.count + 1)
            for (j, cb) in b.enumerated() { cur[j + 1] = min(prev[j] + (ca == cb ? 0 : 1), prev[j + 1] + 1, cur[j] + 1) }
            prev = cur
        }
        return prev[b.count]
    }

    static func similarity(_ a: String, _ b: String) -> Double {
        let n = max(a.count, b.count)
        return n == 0 ? 0 : 1 - Double(levenshtein(a, b)) / Double(n)
    }

    static func allowedEdits(_ n: Int) -> Int { n <= 6 ? 1 : (n <= 10 ? 2 : 3) }

    /// True when `spoken` sounds like `name`: same sound key, or a near miss that keeps the first
    /// sound and the consonant skeleton. Names under four letters match exactly only.
    static func near(_ spoken: String, _ name: String) -> Bool {
        let sq = Fuzzy.squash(spoken), nq = Fuzzy.squash(name)
        guard sq.count >= 3, nq.count >= 4 else { return false }
        let sk = key(sq), nk = key(nq)
        guard sk.first == nk.first else { return false }
        if sk == nk { return true }
        let n = max(sq.count, nq.count)
        guard sq.count >= 4, abs(sq.count - nq.count) <= allowedEdits(n) else { return false }
        return levenshtein(sq, nq) <= allowedEdits(n) && similarity(skeleton(sk), skeleton(nk)) >= 0.8
    }

    /// Looser test for choosing among a short list of installed apps: the same first sound and
    /// at most one edit (two for long names) between the sound keys, so "Comment" finds "Comet".
    static func nearAmong(_ spoken: String, _ name: String) -> Bool {
        if near(spoken, name) { return true }
        let sk = key(Fuzzy.squash(spoken)), nk = key(Fuzzy.squash(name))
        guard sk.count >= 4, nk.count >= 4, sk.first == nk.first else { return false }
        return levenshtein(sk, nk) <= allowedEdits(max(sk.count, nk.count))
    }
}
