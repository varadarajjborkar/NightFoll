import AppKit
import Foundation
import MCP

enum MediaRemote {
    private static let handle = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_NOW)
    // MRMediaRemoteCommand values
    static let play: Int32 = 0, pause: Int32 = 1, togglePlayPause: Int32 = 2, nextTrack: Int32 = 4, previousTrack: Int32 = 5

    /// Sends a command to the system's Now Playing app. Returns false when the symbol is missing.
    static func send(_ command: Int32) -> Bool {
        guard let h = handle, let s = dlsym(h, "MRMediaRemoteSendCommand") else { return false }
        typealias F = @convention(c) (Int32, CFDictionary?) -> Bool
        return unsafeBitCast(s, to: F.self)(command, nil)
    }
}

enum Files {
    static func expand(_ p: String) -> String { (p as NSString).expandingTildeInPath }

    /// Resolves a user path; a bare file name is searched in the usual folders and Spotlight.
    static func resolve(_ raw: String) async throws -> URL {
        let p = expand(raw.trimmingCharacters(in: .whitespacesAndNewlines))
        if FileManager.default.fileExists(atPath: p) { return URL(fileURLWithPath: p) }
        if !raw.contains("/") {
            let home = NSHomeDirectory()
            for dir in ["Desktop", "Documents", "Downloads"] {
                let c = "\(home)/\(dir)/\(raw)"
                if FileManager.default.fileExists(atPath: c) { return URL(fileURLWithPath: c) }
            }
            let hits = await search(name: raw, limit: 5, nameOnly: true)
            if hits.count == 1 { return URL(fileURLWithPath: hits[0]) }
            if hits.count > 1 { throw ToolFailure(.ambiguous, "'\(raw)' matches \(hits.count) files", extra: ["candidates": .strings(hits)]) }
        }
        throw ToolFailure(.notFound, "no file or folder at '\(raw)'")
    }

    static let excluded = ["/Library/", "/.Trash/", "/node_modules/", "/.git/", "/.build/", "/.cache/", "/Caches/", ".app/Contents/"]

    static func search(name query: String, limit: Int, nameOnly: Bool) async -> [String] {
        let home = NSHomeDirectory()
        var results: [String] = []
        func add(_ lines: String) {
            for l in lines.split(separator: "\n").map(String.init) where !results.contains(l) {
                if l.hasPrefix(home + "/Library/") || excluded.contains(where: { l.contains($0) }) { continue }
                results.append(l)
            }
        }
        let byName = await Shell.run("/usr/bin/mdfind", ["-onlyin", home, "-name", query], timeout: 10)
        add(byName.stdout)
        if !nameOnly, results.count < limit {
            let byContent = await Shell.run("/usr/bin/mdfind", ["-onlyin", home, query], timeout: 10)
            add(byContent.stdout)
        }
        return Array(results.prefix(limit))
    }
}

extension ToolRegistry {
    func registerMisc() {
        for (tool, cmd, key, verb) in [
            ("media_play_pause", MediaRemote.togglePlayPause, Int32(16), "toggle play and pause"),
            ("media_next", MediaRemote.nextTrack, Int32(17), "skip to the next track"),
            ("media_previous", MediaRemote.previousTrack, Int32(18), "go back to the previous track"),
        ] {
            register(tool) { args in
                if args.dry { return args.wouldDo(verb, ["route": .string("MediaRemote")]) }
                if MediaRemote.send(cmd) { return ToolOutput("Done: \(verb).", ["route": .string("MediaRemote")]) }
                try Keyboard.requirePostAccess()
                Keyboard.mediaKey(key)
                return ToolOutput("Done: \(verb).", ["route": .string("media_key")])
            }
        }

        register("camera_open") { args in
            guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.PhotoBooth") else {
                throw ToolFailure(.unsupported, "Photo Booth is not installed")
            }
            if args.dry { return args.wouldDo("open Photo Booth", ["app": .string("Photo Booth")]) }
            let was = !NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.PhotoBooth").isEmpty
            let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
            do { _ = try await NSWorkspace.shared.openApplication(at: url, configuration: cfg) } catch {
                throw ToolFailure(.failed, "could not open Photo Booth: \(error.localizedDescription)")
            }
            return ToolOutput(was ? "Photo Booth is in front." : "Opened Photo Booth; the camera starts with it.",
                              ["app": .string("Photo Booth"), "launched": .bool(!was)])
        }

        register("file_open") { args in
            let url = try await Files.resolve(try args.requireString("path"))
            if args.dry { return args.wouldDo("open \(url.path)", ["path": .string(url.path)]) }
            let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
            do { _ = try await NSWorkspace.shared.open(url, configuration: cfg) } catch {
                throw ToolFailure(.failed, "could not open \(url.lastPathComponent): \(error.localizedDescription)")
            }
            return ToolOutput("Opened \(url.lastPathComponent).", ["path": .string(url.path)])
        }

        register("file_reveal") { args in
            let url = try await Files.resolve(try args.requireString("path"))
            if args.dry { return args.wouldDo("reveal \(url.path) in Finder", ["path": .string(url.path)]) }
            NSWorkspace.shared.activateFileViewerSelecting([url])
            return ToolOutput("Revealed \(url.lastPathComponent) in Finder.", ["path": .string(url.path)])
        }

        register("file_search") { args in
            let q = try args.requireString("query")
            let limit = max(1, min(50, args.int("limit") ?? 10))
            let paths = await Files.search(name: q, limit: limit, nameOnly: false)
            let fm = FileManager.default
            let list: [Value] = paths.map { p in
                var o: [String: Value] = ["path": .string(p), "name": .string((p as NSString).lastPathComponent)]
                if let a = try? fm.attributesOfItem(atPath: p) {
                    if let d = a[.modificationDate] as? Date { o["modified"] = .string(ISO8601DateFormatter().string(from: d)) }
                    if let sz = a[.size] as? Int { o["bytes"] = .int(sz) }
                    o["is_directory"] = .bool((a[.type] as? FileAttributeType) == .typeDirectory)
                }
                return .object(o)
            }
            return ToolOutput("\(paths.count) result(s) for '\(q)'.", ["results": .array(list), "count": .int(paths.count)])
        }
    }
}
