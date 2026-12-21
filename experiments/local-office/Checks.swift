import Foundation

@main
struct Checks {
    static func rejects(_ body: () throws -> Void) {
        do { try body(); fatalError("unexpected acceptance") } catch {}
    }

    static func main() throws {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let manager = FileManager.default
        try manager.createDirectory(at: path, withIntermediateDirectories: false)
        defer { try? manager.removeItem(at: path) }

        let cast = path.appendingPathComponent("cast.json")
        let saved = path.appendingPathComponent("memories.json")
        let profile = """
            {"people":{"P1":{"traits":"first","quotes":["sample one"]},
                       "P2":{"traits":"second","quotes":["sample two"]}},
             "bonds":{"P1:P2":"forward","P2:P1":"reverse"}}
            """
        func write(_ text: String) throws {
            try Data(text.utf8).write(to: cast)
        }
        try write(profile.replacingOccurrences(of: "reverse", with: ""))
        rejects { _ = try Office(directory: path.path) }
        try write(profile)
        var office = try Office(directory: path.path)
        precondition(office.actor == "P1" && office.history.isEmpty)
        precondition(office.prompt.contains("forward") && office.prompt.contains("sample one"))
        let first = Move(action: .visit, target: "P2")
        rejects { try office.accept(first, "SaMPle TWO!", "curious") }
        rejects { try office.accept(first, "\u{1b}hidden", "curious") }
        rejects { try office.accept(Move(action: .visit, target: "P1"), "Test", "curious") }
        precondition(office.history.isEmpty)
        try office.accept(first, "test line A", "curious")
        precondition(office.actor == "P2" && office.prompt.contains("reverse"))
        precondition(office.prompt.contains("test line A"))
        let reply = Move(action: .pause, target: "P1")
        rejects { try office.accept(reply, "Test line a.", "curious") }
        try office.accept(reply, "test line B", "grateful")
        precondition(office.history.last?.inReplyTo == 1 && office.history.last?.memoryOf == 1)
        precondition(!office.options.contains(first))
        let candidate = try office.export()
        precondition(!manager.fileExists(atPath: saved.path))
        let attrs = try manager.attributesOfItem(atPath: candidate.path)
        precondition(attrs[.posixPermissions] as? Int == 0o600)
        try manager.moveItem(at: candidate, to: saved)
        var resumed = try Office(directory: path.path)
        precondition(resumed.history == office.history && resumed.prompt.contains("test line B"))
        let quiet = Move(action: .coffee, target: nil)
        try resumed.accept(quiet, "", "neutral")
        try resumed.accept(Move(action: .visit, target: "P1"), "test line C", "neutral")
        precondition(resumed.history.last?.memoryOf == 2 && resumed.history.last?.inReplyTo == nil)
        precondition(resumed.history.last?.seq == 4)
        var broken = resumed.history
        broken.removeFirst()
        try JSONEncoder().encode(broken).write(to: saved)
        rejects { _ = try Office(directory: path.path) }
        try manager.removeItem(at: saved)
        try manager.createSymbolicLink(at: saved, withDestinationURL: cast)
        rejects { _ = try Office(directory: path.path) }
        try manager.removeItem(at: saved)
        let other = path.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        try manager.moveItem(at: path, to: other)
        defer { try? manager.removeItem(at: other) }
        try manager.createSymbolicLink(at: path, withDestinationURL: other)
        rejects { _ = try resumed.export() }
        try manager.removeItem(at: path)
        try manager.moveItem(at: other, to: path)
        try manager.createDirectory(at: path.appendingPathComponent(".git"), withIntermediateDirectories: false)
        rejects { _ = try Office(directory: path.path) }
        rejects { _ = try resumed.export() }
        print("Passed: local profiles, direction, reply links, memory import, voice, validation, privacy.")
    }
}
