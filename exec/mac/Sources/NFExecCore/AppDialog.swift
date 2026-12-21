import AppKit
import Foundation

/// The dialog an app is waiting on (a save prompt that stops a quit, a sheet, an alert), read from
/// its windows' accessibility structure: sheets, windows with a dialog subrole, and alert-shaped
/// windows (a few texts and buttons, no other controls). Read only: nothing is pressed.
enum AppDialog {
    struct Found: Equatable {
        var title: String
        var texts: [String]
        var buttons: [String]

        var sentence: String {
            var s = title.isEmpty ? "a dialog" : "a dialog titled '\(title)'"
            if let t = texts.first { s += " that says '\(t.count > 120 ? String(t.prefix(120)) + "..." : t)'" }
            if !buttons.isEmpty { s += " with the buttons \(buttons.map { "'\($0)'" }.joined(separator: ", "))" }
            return s
        }
    }

    private static let dialogSubroles: Set<String> = ["AXDialog", "AXSystemDialog", "AXFloatingWindow"]

    /// Texts and buttons below a node (depth 6, 120 nodes), never pressing anything.
    private static func contents(_ n: StripNode) -> (texts: [String], buttons: [String], others: Int) {
        var texts: [String] = [], buttons: [String] = []
        var others = 0
        var queue: [(StripNode, Int)] = [(n, 0)]
        var i = 0
        while i < queue.count, i < 120 {
            let (node, d) = queue[i]; i += 1
            switch node.role {
            case "AXStaticText":
                let t = node.label.isEmpty ? node.text : node.label
                if !t.isEmpty { texts.append(t) }
            case "AXButton":
                if !node.label.isEmpty { buttons.append(node.label) }
            case "AXTextField", "AXTextArea", "AXTable", "AXOutline", "AXList", "AXWebArea", "AXTabGroup", "AXToolbar", "AXMenuBar":
                others += 1
            default: break
            }
            if d < 6 { for k in node.kids() { queue.append((k, d + 1)) } }
        }
        return (texts, buttons, others)
    }

    /// The first dialog among a process's windows, or nil when it shows none.
    static func find(windows: [StripNode]) -> Found? {
        for w in windows {
            // A sheet hangs off a window (an AXSheet child).
            if let sheet = w.kids().first(where: { $0.role == "AXSheet" }) {
                let c = contents(sheet)
                return Found(title: w.label, texts: c.texts, buttons: c.buttons)
            }
            if dialogSubroles.contains(w.subrole) {
                let c = contents(w)
                return Found(title: w.label, texts: c.texts, buttons: c.buttons)
            }
            // An alert that has no dialog subrole: text and buttons only, a title bar of its own.
            let c = contents(w)
            if !c.buttons.isEmpty, !c.texts.isEmpty, c.others == 0, c.buttons.count <= 4, c.texts.count <= 4, windows.count > 1 {
                return Found(title: w.label, texts: c.texts, buttons: c.buttons)
            }
        }
        return nil
    }

    static func read(pid: pid_t) -> Found? {
        guard AXIsProcessTrusted() else { return nil }
        return find(windows: AX.windows(of: pid).map { AXStripNode($0) })
    }
}
