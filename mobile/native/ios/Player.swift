import Foundation
import AVFoundation
import MediaPlayer
import Combine
import UIKit

typealias Fields = [String: Any]

struct Track: Identifiable {
    let id: String
    let shareURL: URL?
    let title: String
    let artist: String
    let playable: Bool
    let song: Bool
    init(_ data: Fields) {
        let video = data["id"] as? String ?? ""
        let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-")
        shareURL = data["source"] as? String != "local" && video.utf8.count == 11 &&
            video.unicodeScalars.allSatisfy { allowed.contains($0) }
            ? URL(string: "https://music.youtube.com/watch?v=" + video) : nil
        id = data["key"] as? String ?? ""
        title = data["title"] as? String ?? ""
        artist = data["subtitle"] as? String ?? ""
        let isSong = data["kind"] as? String == "song"
        song = isSong
        playable = data["opensPlayback"] as? Bool == true || isSong
    }
}

private final class Bridge {
    static let shared = Bridge()
    private let gate = NSCondition()
    private var commands: [Data] = []
    private var closed = false
    weak var player: Player?

    func start(root: URL) {
        let path = Array(root.path.utf8)
        let thread = Thread {
            let code = path.withUnsafeBufferPointer { buffer in
                neisora_mobile_run(buffer.baseAddress, buffer.count, { dispatch in
                    guard let send = dispatch else { return 1 }
                    while let message = Bridge.shared.next() {
                        message.withUnsafeBytes { bytes in
                            send(bytes.bindMemory(to: CChar.self).baseAddress, bytes.count)
                        }
                    }
                    return 0
                }, { bytes, length in
                    guard let bytes = bytes else { return }
                    let data = Data(bytes: bytes, count: length)
                    guard let event = try? JSONSerialization.jsonObject(with: data) as? Fields else { return }
                    DispatchQueue.main.async { Bridge.shared.player?.apply(event) }
                })
            }
            DispatchQueue.main.async {
                if code != 0 { Bridge.shared.player?.notice = "Не удалось запустить плеер" }
            }
        }
        thread.stackSize = 8 * 1024 * 1024
        thread.name = "neisora-backend"
        thread.start()
    }

    private func next() -> Data? {
        gate.lock()
        defer { gate.unlock() }
        while commands.isEmpty && !closed { gate.wait() }
        return closed ? nil : commands.removeFirst()
    }

    func submit(_ payload: Fields) -> Bool {
        guard let data = try? JSONSerialization.data(withJSONObject: payload), data.count <= 65536 else { return false }
        gate.lock()
        defer { gate.unlock() }
        guard !closed, commands.count < 128 else { return false }
        commands.append(data)
        gate.signal()
        return true
    }

    func shutdown() {
        gate.lock()
        closed = true
        gate.broadcast()
        gate.unlock()
    }
}

final class Player: ObservableObject {
    static let shared = Player()
    @Published var current: Track?
    @Published var cover: UIImage?
    private var coverKey = ""
    private var coverRank = 0
    @Published var library: [Track] = []
    @Published var feed: [Track] = []
    @Published var queue: [Track] = []
    @Published var page = "local"
    @Published var heading = "На устройстве"
    @Published var status = ""
    @Published var notice = ""
    @Published var position = 0.0
    @Published var duration = 0.0
    @Published var volume = 70.0
    @Published var paused = true
    @Published var buffering = false
    @Published var more = false
    @Published var selected = 0
    @Published private(set) var generation: UInt64 = 0
    @Published var timedLines: [(time: Double, text: String)] = []
    @Published var plain = ""
    @Published var lyricStatus = ""
    @Published var lyricOffset = 0.0
    @Published var dynamic = false
    @Published var canUndo = false
    @Published var queueMore = false
    @Published var shuffled = false
    private var account: UInt64 = 0
    private var view: UInt64 = 0
    private var upcoming: [Track]?
    private var upcomingState: Fields?
    private var local: [Track]?
    private(set) var queueID = ""
    private var nextQueueID = ""
    private var root: URL?
    private let imports = DispatchQueue(label: "neisora.import")
    private var lastMediaUpdate: TimeInterval = 0

    private init() {
        do {
            let path = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                                   appropriateFor: nil, create: true)
            root = path
            Bridge.shared.player = self
            Bridge.shared.start(root: path)
            send("initialize")
            send("local")
            systemControls()
        } catch { notice = "Не удалось открыть хранилище" }
    }

    func send(_ action: String, _ fields: Fields = [:]) {
        var request = fields
        request["action"] = action
        if account > 0 { request["account"] = String(account) }
        if !Bridge.shared.submit(request) { notice = "Плеер занят. Повторите действие." }
    }

    func play(_ action: String, _ fields: Fields = [:]) {
        do {
            let audio = AVAudioSession.sharedInstance()
            try audio.setCategory(.playback)
            try audio.setActive(true)
            send(action, fields)
        } catch { notice = "Не удалось открыть аудиовыход" }
    }

    func select(_ index: Int) {
        play("select", ["index": index, "generation": queueID])
    }

    func enqueue(_ track: Track, next: Bool) {
        let args: Fields = ["key":track.id,"next":next]
        if queue.isEmpty { play("enqueue", args) } else { send("enqueue", args) }
    }

    var activeLine: Int {
        var low = 0, high = timedLines.count
        while low < high {
            let mid = (low+high)/2
            if timedLines[mid].time <= position-lyricOffset+0.08 { low = mid+1 }
            else { high = mid }
        }
        return low-1
    }

    func seek(_ target: Double, generation expected: UInt64) {
        guard expected == generation, target.isFinite else { return }
        send("seek", ["generation": String(generation), "value": min(duration, max(0, target))])
    }

    private func tracks(_ data: Any?) -> [Track] {
        (data as? [Fields] ?? []).map(Track.init)
    }

    private func sections(_ data: Any?) -> [Track] {
        (data as? [Fields] ?? []).flatMap { tracks($0["items"]) }
    }

    private func artwork(_ event: Fields) {
        let rank = (event["priority"] as? Int ?? 0)*2048 + (event["size"] as? Int ?? 0)
        guard let key = event["key"] as? String, key == coverKey, !key.isEmpty,
              rank > coverRank, let raw = event["url"] as? String,
              let url = URL(string: raw), url.isFileURL, let root = root else { return }
        let token = generation, epoch = account
        DispatchQueue.global(qos: .utility).async {
            let file = URL(fileURLWithPath: url.path).resolvingSymlinksInPath()
            let profile = root.appendingPathComponent("local.kumite.vesper").resolvingSymlinksInPath()
            guard ["local-art", "remote-artwork"].contains(where: {
                profile.appendingPathComponent($0).path == file.deletingLastPathComponent().path
            }), let image = UIImage(contentsOfFile: file.path),
               let thumbnail = image.preparingThumbnail(of: CGSize(width: 1024, height: 1024)) else { return }
            DispatchQueue.main.async {
                guard token == self.generation, epoch == self.account,
                      key == self.coverKey, rank > self.coverRank else { return }
                self.cover = thumbnail
                self.coverRank = rank
                self.updateMedia(force: true)
            }
        }
    }

    func apply(_ event: Fields) {
        let type = event["type"] as? String ?? ""
        var patch = type == "playback" ? event : event["state"] as? Fields ?? [:]
        let user = UInt64(event["accountGeneration"] as? String ?? patch["accountGeneration"] as? String ?? "") ?? account
        let request = UInt64(event["viewGeneration"] as? String ?? "") ?? view
        let token = UInt64(event[type == "playback" ? "generation" : "playbackGeneration"] as? String ?? "") ?? generation
        guard user >= account, request >= view, token >= generation else { return }
        if user != account {
            account = user
            local = nil
            upcoming = nil
            upcomingState = nil
            feed = []
            library = []
            queue = []
            queueID = ""
            current = nil
            cover = nil
            coverKey = ""
            coverRank = 0
            timedLines = []
            plain = ""
            lyricStatus = ""
            lyricOffset = 0
            position = 0
            duration = 0
            paused = true
            buffering = false
            canUndo = false
            queueMore = false
            dynamic = false
            shuffled = false
        }
        if request != view { view = request; local = nil }
        if token != generation {
            generation = token
            upcoming = nil
            upcomingState = nil
            position = 0
            duration = 0
            cover = nil
            coverKey = ""
            coverRank = 0
            timedLines = []
            plain = ""
            lyricStatus = ""
            lyricOffset = 0
        }
        switch type {
        case "artwork":
            artwork(event)
            return
        case "queue-start":
            nextQueueID = patch["queueGeneration"] as? String ?? ""
            upcoming = []
            upcomingState = patch
            return
        case "queue-chunk":
            upcoming?.append(contentsOf: tracks(event["items"]))
            return
        case "queue-end":
            guard let items = upcoming, let snapshot = upcomingState else { return }
            queue = items
            queueID = nextQueueID
            patch = snapshot
            upcoming = nil
            upcomingState = nil
        case "library-start": local = event["append"] as? Bool == true ? library : []
        case "library-chunk": local?.append(contentsOf: tracks(event["items"]))
        case "library-end":
            if let items = local { library = items }
            local = nil
        case "append-sections": feed.append(contentsOf: sections(event["sections"]))
        default: break
        }
        if let item = patch["current"] as? Fields {
            current = item.isEmpty ? nil : Track(item)
            let key = item["image"] as? String ?? ""
            if key != coverKey {
                coverKey = key
                coverRank = 0
                cover = nil
                if !key.isEmpty { send("artwork", ["image": key, "large": true]) }
            }
        }
        if let value = patch["queueIndex"] as? Int { selected = value }
        if let value = patch["dynamic"] as? Bool { dynamic = value }
        if let value = patch["shuffled"] as? Bool { shuffled = value }
        if let value = patch["canUndoQueue"] as? Bool { canUndo = value }
        if let value = patch["queueHasMore"] as? Bool { queueMore = value }
        if let value = patch["lyricsStatus"] as? String { lyricStatus = value }
        if let value = patch["lyricsOffset"] as? Double { lyricOffset = value }
        if let raw = patch["lyrics"] {
            let lyrics = raw as? Fields ?? [:]
            plain = lyrics["plain"] as? String ?? ""
            let lines = lyrics["lines"] as? [Fields] ?? []
            timedLines = lyrics["synced"] as? Bool == true ? lines.compactMap { line in
                guard let time = line["time"] as? Double, let text = line["text"] as? String else { return nil }
                return (time, text)
            } : []
        }
        if let value = patch["page"] as? String { page = value }
        if let value = patch["title"] as? String { heading = value }
        if let value = patch["status"] as? String { status = value }
        if let value = patch["notice"] as? String, !value.isEmpty { notice = value }
        if let value = patch["playerStatus"] as? String, !value.isEmpty,
           patch["active"] as? Bool == false, patch["buffering"] as? Bool == false { notice = value }
        if let groups = patch["sections"] { feed = sections(groups) }
        if let value = patch["hasMore"] as? Bool { more = value }
        if let loaded = patch["localLoaded"] as? Int { more = loaded < (patch["localTotal"] as? Int ?? 0) }
        if let value = patch["duration"] as? Double { duration = value }
        if let value = patch["volume"] as? Double { volume = value }
        if let value = patch["position"] as? Double { position = value }
        if let value = patch["buffering"] as? Bool { buffering = value }
        if let value = patch["paused"] as? Bool { paused = value }
        updateMedia(force: type != "playback")
    }

    func importDocuments(_ urls: [URL]) {
        guard let folder = root?.appendingPathComponent("Music", isDirectory: true) else { return }
        guard urls.count <= 100 else { notice = "Выберите до 100 файлов"; return }
        send("local")
        imports.async {
            let manager = FileManager.default
            let lyrics = urls.filter { $0.pathExtension.lowercased() == "lrc" }
            let audio = urls.filter { $0.pathExtension.lowercased() != "lrc" }
            var count = 0, paired = 0
            for source in audio {
                guard source.isFileURL, source.startAccessingSecurityScopedResource() else { continue }
                defer { source.stopAccessingSecurityScopedResource() }
                do {
                    try manager.createDirectory(at: folder, withIntermediateDirectories: true)
                    let ext = source.pathExtension.lowercased()
                    guard ["mp3","flac","m4a","mp4","ogg","opus","wav","aac","aif","aiff","wv","ape"].contains(ext) else { continue }
                    let info = try source.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey])
                    guard info.isRegularFile == true, let size = info.fileSize, size > 0, size <= 536870912 else { continue }
                    var target = folder.appendingPathComponent(source.lastPathComponent)
                    if manager.fileExists(atPath: target.path) ||
                        manager.fileExists(atPath: target.deletingPathExtension().appendingPathExtension("lrc").path) {
                        target = folder.appendingPathComponent(UUID().uuidString).appendingPathExtension(ext)
                    }
                    let temp = folder.appendingPathComponent(UUID().uuidString + ".part")
                    defer { try? manager.removeItem(at: temp) }
                    try manager.copyItem(at: source, to: temp)
                    try manager.moveItem(at: temp, to: target)
                    count += 1
                    let matches = lyrics.filter {
                        $0.deletingPathExtension().lastPathComponent == source.deletingPathExtension().lastPathComponent
                    }
                    guard matches.count == 1, let lrc = matches.first, lrc.isFileURL,
                          lrc.startAccessingSecurityScopedResource() else { continue }
                    defer { lrc.stopAccessingSecurityScopedResource() }
                    let handle = try FileHandle(forReadingFrom: lrc)
                    defer { try? handle.close() }
                    guard let data = try handle.read(upToCount: 524289), data.count <= 524288,
                          !data.isEmpty, String(data: data, encoding: .utf8) != nil else { continue }
                    try data.write(to: target.deletingPathExtension().appendingPathExtension("lrc"),
                                   options: .withoutOverwriting)
                    paired += 1
                } catch { continue }
            }
            let message = "Добавлено треков: \(count) из \(audio.count)" +
                (lyrics.isEmpty ? "" : ". Текстов: \(paired)")
            DispatchQueue.main.async {
                self.send("scan-local")
                self.notice = message
            }
        }
    }

    private func systemControls() {
        let center = MPRemoteCommandCenter.shared()
        center.playCommand.addTarget { _ in
            DispatchQueue.main.async { if self.paused { self.play("toggle") } }
            return .success
        }
        center.pauseCommand.addTarget { _ in
            DispatchQueue.main.async { if !self.paused { self.send("toggle") } }
            return .success
        }
        center.nextTrackCommand.addTarget { _ in DispatchQueue.main.async { self.play("next") }; return .success }
        center.previousTrackCommand.addTarget { _ in DispatchQueue.main.async { self.play("previous") }; return .success }
        center.changePlaybackPositionCommand.addTarget { event in
            guard let seek = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            DispatchQueue.main.async { self.seek(seek.positionTime, generation: self.generation) }
            return .success
        }
        let notifications = NotificationCenter.default
        notifications.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { note in
            if note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue {
                self.send("stop")
            }
        }
        notifications.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { note in
            if note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
                self.send("stop")
            }
        }
    }

    private func updateMedia(force: Bool) {
        guard let track = current else { return }
        let now = ProcessInfo.processInfo.systemUptime
        guard force || now - lastMediaUpdate > 1 else { return }
        lastMediaUpdate = now
        var metadata: Fields = [
            MPMediaItemPropertyTitle: track.title, MPMediaItemPropertyArtist: track.artist,
            MPMediaItemPropertyPlaybackDuration: duration, MPNowPlayingInfoPropertyElapsedPlaybackTime: position,
            MPNowPlayingInfoPropertyPlaybackRate: paused || buffering ? 0.0 : 1.0
        ]
        if let image = cover {
            metadata[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = metadata
    }
}
