import Darwin
import Foundation

enum Action: String, CaseIterable {
    case work, coffee, visit, window, pizza, pet, pause
}

struct Move: Equatable {
    let action: Action
    let target: String?
    var label: String { action.rawValue + (target.map { " " + $0 } ?? "") }
}

struct Memory: Codable, Equatable {
    let seq: Int
    let actor, target, line, impression, scene: String
    let memoryOf, inReplyTo: Int?
}

private struct Profile: Decodable {
    struct Voice: Decodable {
        let traits: String
        let quotes: [String]
    }
    let people: [String: Voice]
    let bonds: [String: String]
}

enum LabError: Error { case unsafePath, invalidInput, invalidTurn, unavailable }

private struct Resident {
    var place: String
    var turns = 0
    var recent: [Action] = []
    var focus = 3
    var hunger = 2
}

struct Office {
    static let feelings = ["amused", "grateful", "impressed", "curious", "skeptical", "neutral"]
    private static let maxBytes = 8 * 1024 * 1024
    private static let maxLine = 180
    private static let maxField = 300
    private static let maxName = 32
    private static let maxQuotes = 4
    private static let castSize = 2...4
    private static let replyLimit = 3
    private static let cooldown = 2
    private static let capacity = 5
    private let directory: URL
    private let profile: Profile
    private var residents: [String: Resident] = [:]
    private var previous: [String: Memory] = [:]
    private var used: Set<String> = []
    private var pending: Memory?
    private var chain = 0
    private var sequence = 0
    private(set) var history: [Memory] = []
    private(set) var actor: String

    // This lab never defaults to the current checkout or stores data in it.
    private static func checkDirectory(_ dir: URL) throws {
        guard dir.resolvingSymlinksInPath().path == dir.path else { throw LabError.unsafePath }
        var parent = dir
        while true {
            guard parent.lastPathComponent != ".git",
                  !FileManager.default.fileExists(atPath: parent.appendingPathComponent(".git").path)
            else { throw LabError.unsafePath }
            if parent.path == "/" { return }
            parent.deleteLastPathComponent()
        }
    }

    private static func read<T: Decodable>(_ type: T.Type, at path: URL, fallback: T? = nil) throws -> T {
        let fd = Darwin.open(path.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0, errno == ENOENT, let fallback { return fallback }
        guard fd >= 0 else { throw LabError.unsafePath }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
              info.st_size <= maxBytes, let data = try file.read(upToCount: maxBytes + 1),
              data.count == info.st_size else { throw LabError.invalidInput }
        return try JSONDecoder().decode(type, from: data)
    }

    func export() throws -> URL {
        try Self.checkDirectory(directory)
        let data = try JSONEncoder().encode(history)
        guard data.count <= Self.maxBytes else { throw LabError.invalidInput }
        let url = directory.appendingPathComponent("candidate-\(UUID().uuidString).json")
        let fd = Darwin.open(url.path, O_CREAT | O_EXCL | O_NOFOLLOW | O_WRONLY, 0o600)
        guard fd >= 0 else { throw LabError.unsafePath }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        try file.write(contentsOf: data)
        try file.close()
        return url
    }

    private static func valid(_ text: String, _ limit: Int) -> Bool {
        !text.allSatisfy(\.isWhitespace) && text.utf8.count <= limit * 4 && text.count <= limit
            && !text.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) }
    }

    private static func normalized(_ text: String) -> String {
        text.lowercased().filter { $0.isLetter || $0.isNumber }
    }

    init(directory path: String) throws {
        guard path.hasPrefix("/") else { throw LabError.unsafePath }
        directory = URL(fileURLWithPath: path).resolvingSymlinksInPath()
        try Self.checkDirectory(directory)
        profile = try Self.read(Profile.self, at: directory.appendingPathComponent("cast.json"))
        let names = profile.people.keys.sorted()
        guard Self.castSize.contains(names.count), let first = names.first else { throw LabError.invalidInput }
        actor = first
        for (name, voice) in profile.people {
            guard Self.valid(name, Self.maxName), !name.contains(":"),
                  Self.valid(voice.traits, Self.maxField), (1...Self.maxQuotes).contains(voice.quotes.count),
                  voice.quotes.allSatisfy({ Self.valid($0, Self.maxLine) }) else { throw LabError.invalidInput }
            used.formUnion(voice.quotes.map(Self.normalized))
            residents[name] = Resident(place: "desk:\(name)")
            for peer in names where peer != name {
                guard let bond = profile.bonds["\(name):\(peer)"], Self.valid(bond, Self.maxField)
                else { throw LabError.invalidInput }
            }
        }
        // Quiet turns take sequence numbers but have no conversation record.
        let saved = try Self.read([Memory].self, at: directory.appendingPathComponent("memories.json"), fallback: [])
        for event in saved {
            let last = previous["\(event.actor):\(event.target)"]
            guard event.seq > sequence, event.seq < Int.max, residents[event.actor] != nil,
                  residents[event.target] != nil, event.actor != event.target,
                  Self.valid(event.line, Self.maxLine), Self.valid(event.scene, Self.maxField),
                  Self.feelings.contains(event.impression), event.memoryOf == last?.seq,
                  event.inReplyTo == nil || (event.inReplyTo == last?.seq && last?.actor == event.target)
            else { throw LabError.invalidInput }
            sequence = event.seq
            remember(event)
        }
    }

    private mutating func remember(_ event: Memory) {
        history.append(event)
        used.insert(Self.normalized(event.line))
        previous["\(event.actor):\(event.target)"] = event
        previous["\(event.target):\(event.actor)"] = event
    }

    var options: [Move] {
        guard let person = residents[actor] else { return [] }
        var choices = [Move]()
        let peers = residents.keys.filter { $0 != actor }
        for action in Action.allCases where !person.recent.contains(action) {
            if action == .work && person.focus == 0 { continue }
            if action == .pizza && person.hunger == 0 { continue }
            if action.rawValue == person.place { continue }
            if action != .visit { choices.append(Move(action: action, target: nil)) }
            for peer in peers {
                let nearby = residents[peer]?.place == person.place
                if action == .visit ? !nearby : nearby || pending?.actor == peer {
                    choices.append(Move(action: action, target: peer))
                }
            }
        }
        return choices
    }

    private var scene: String {
        let detail = residents.keys.sorted().map { "\($0) at \(residents[$0]?.place ?? "")" }
        return detail.joined(separator: "; ")
    }

    var prompt: String {
        guard let voice = profile.people[actor], let person = residents[actor] else { return "" }
        let context = residents.keys.sorted().filter { $0 != actor }.map { peer in
            let key = "\(actor):\(peer)"
            let last = previous[key].map { "\($0.actor) (\($0.impression)): \($0.line)" } ?? "none"
            return "\(peer): \(profile.bonds[key] ?? ""). Last exchange: \(last)"
        }
        return """
        You play \(actor). \(voice.traits)
        Voice examples for tone only: \(voice.quotes.joined(separator: " / "))
        \(scene). Focus \(person.focus)/\(Self.capacity), hunger \(person.hunger)/\(Self.capacity).
        \(context.joined(separator: "\n"))
        \(pending.map { "Consider answering \($0.actor)." } ?? "")
        """
    }

    mutating func accept(_ move: Move, _ line: String, _ impression: String) throws {
        guard var person = residents[actor], options.contains(move), sequence < Int.max - 1,
              Self.feelings.contains(impression) else { throw LabError.invalidTurn }
        let reply = pending?.actor == move.target && pending != nil ? pending?.seq : nil
        if let peer = move.target {
            let norm = Self.normalized(line)
            guard Self.valid(line, Self.maxLine), !norm.isEmpty, !used.contains(norm)
            else { throw LabError.invalidTurn }
            let event = Memory(seq: sequence + 1, actor: actor, target: peer, line: line,
                               impression: impression, scene: scene,
                               memoryOf: previous["\(actor):\(peer)"]?.seq, inReplyTo: reply)
            remember(event)
            pending = event
        } else {
            guard line.isEmpty else { throw LabError.invalidTurn }
            pending = nil
        }
        sequence += 1
        switch move.action {
        case .visit: person.place = residents[move.target ?? ""]?.place ?? person.place
        case .pause: break
        case .work: person.place = "desk:\(actor)"
        default: person.place = move.action.rawValue
        }
        person.focus = min(Self.capacity, max(0, person.focus + (move.action == .work ? -1 : 1)))
        person.hunger = move.action == .pizza ? 0 : min(Self.capacity, person.hunger + 1)
        person.recent = (person.recent + [move.action]).suffix(Self.cooldown)
        person.turns += 1
        residents[actor] = person
        chain = reply == nil ? 1 : chain + 1
        if let peer = move.target, chain < Self.replyLimit {
            actor = peer
        } else {
            rotate()
        }
    }

    mutating func rotate() {
        chain = 0
        pending = nil
        let others = residents.filter { $0.key != actor }
        actor = others.min { ($0.value.turns, $0.key) < ($1.value.turns, $1.key) }?.key ?? actor
    }
}
