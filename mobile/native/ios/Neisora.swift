import SwiftUI
import UniformTypeIdentifiers

@main
struct Neisora: App {
    @StateObject private var player = Player.shared
    var body: some Scene {
        WindowGroup {
            Library(player: player)
                .preferredColorScheme(.dark)
                .tint(Color(red: 0.84, green: 0.78, blue: 1))
        }
    }
}

private struct LabelPair: View {
    let track: Track
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(verbatim: track.title).font(.headline).foregroundColor(.white)
            Text(verbatim: track.artist).font(.subheadline).foregroundColor(.secondary)
        }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct Library: View {
    @ObservedObject var player: Player
    @State private var expanded = false
    @State private var importing = false
    @State private var query = ""
    @State private var localSearch = false
    @State private var localQuery = ""

    var body: some View {
        NavigationStack {
            VStack(spacing: 10) {
                TextField("Поиск в YouTube Music", text: $query)
                    .padding(12).background(.thinMaterial, in: RoundedRectangle(cornerRadius: 16))
                    .submitLabel(.search)
                    .onSubmit {
                        let value = query.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !value.isEmpty { player.send("search", ["query": value]) }
                    }
                Text(verbatim: player.heading).font(.title2.bold())
                    .frame(maxWidth: .infinity, alignment: .leading)
                if !player.status.isEmpty { Text(verbatim: player.status).foregroundColor(.secondary) }
                List {
                    ForEach(player.page == "local" ? player.library : player.feed) { track in
                        Button {
                            if track.playable {
                                player.play("play", ["key": track.id])
                                expanded = true
                            } else { player.send("browse", ["key": track.id]) }
                        } label: { LabelPair(track: track) }
                        .contextMenu {
                            if track.song {
                                Button("Слушать следующим") { player.enqueue(track, next: true) }
                                Button("В конец очереди") { player.enqueue(track, next: false) }
                            }
                        }
                    }
                    if player.more {
                        Button("Показать ещё") { player.send(player.page == "local" ? "more-local" : "more-feed") }
                    }
                }.listStyle(.plain)
                if let track = player.current {
                    HStack {
                        Button { expanded = true } label: { LabelPair(track: track) }
                        Button { player.play("toggle") } label: {
                            Image(systemName: player.paused ? "play.fill" : "pause.fill").frame(width: 44, height: 48)
                        }
                        Button { player.play("next") } label: {
                            Image(systemName: "forward.end.fill").frame(width: 44, height: 48)
                        }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(Color(red: 0.19, green: 0.17, blue: 0.25), in: RoundedRectangle(cornerRadius: 18))
                    .simultaneousGesture(DragGesture(minimumDistance: 15).onEnded { value in
                        let delta = value.translation
                        if -delta.height > max(56, abs(delta.width)*1.4) { expanded = true }
                    })
                }
                HStack {
                    Button("Главная") { player.send("home") }
                    Spacer()
                    Button("Обзор") { player.send("overview") }
                    Spacer()
                    Button("Мои треки") { player.send("local") }
                }.frame(minHeight: 44)
            }
            .padding(.horizontal)
            .navigationTitle("neisora").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                Button { importing = true } label: { Label("Файлы", systemImage: "plus") }
                Menu {
                    Button("Поиск по моим трекам") { localSearch = true }
                    Button("История прослушивания") { player.send("history") }
                    Button("Обновить страницу") { player.send("refresh") }
                    Button("Назад по страницам") { player.send("back") }
                    Button("Вперёд по страницам") { player.send("forward") }
                    Button("Сканировать локальную музыку") { player.send("scan-local") }
                } label: { Label("Навигация", systemImage: "ellipsis") }
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.audio, UTType(filenameExtension: "lrc") ?? .plainText], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { player.importDocuments(urls) }
        }
        .fullScreenCover(isPresented: $expanded) { NowPlaying(player: player) }
        .alert("Поиск по моим трекам", isPresented: $localSearch) {
            TextField("Трек, исполнитель или альбом", text: $localQuery)
            Button("Найти") {
                let value = String(localQuery.prefix(128)).trimmingCharacters(in: .whitespacesAndNewlines)
                player.send("local", ["query":value])
            }
            Button("Все треки") { localQuery = ""; player.send("local") }
            Button("Отмена", role: .cancel) {}
        }
        .alert("neisora", isPresented: Binding(get: { !expanded && !player.notice.isEmpty },
            set: { if !$0 { player.notice = "" } })) { Button("OK") { player.notice = "" } }
            message: { Text(verbatim: player.notice) }
    }
}

private struct NowPlaying: View {
    @ObservedObject var player: Player
    @Environment(\.dismiss) private var dismiss
    @State private var showingQueue = false
    @State private var showingLyrics = false
    @State private var target: Double?
    @State private var expected: UInt64 = 0
    @State private var volume: Double?

    private var pull: some Gesture {
        DragGesture(minimumDistance: 16).onEnded { value in
            let delta = value.translation
            if delta.height > max(56, abs(delta.width)*1.4) { dismiss() }
        }
    }

    private func time(_ seconds: Double) -> String {
        String(format: "%d:%02d", Int(seconds)/60, Int(seconds)%60)
    }

    var body: some View {
        VStack(spacing: 16) {
            HStack {
                Button { dismiss() } label: { Image(systemName: "chevron.down").frame(width: 44, height: 44) }
                Spacer()
                Text("Сейчас играет").bold()
                Spacer()
                Button { showingLyrics = false; showingQueue.toggle() } label: { Image(systemName: "list.bullet").frame(width: 44, height: 44) }
            }.contentShape(Rectangle()).simultaneousGesture(pull)
            if showingQueue {
                QueueView(player: player) { showingQueue = false }
            } else if showingLyrics {
                LyricsView(player: player)
            } else if let cover = player.cover {
                Image(uiImage: cover).resizable().scaledToFit()
                    .clipShape(RoundedRectangle(cornerRadius: 26)).gesture(pull)
            } else {
                RoundedRectangle(cornerRadius: 26)
                    .fill(LinearGradient(colors: [.purple.opacity(0.55), .indigo.opacity(0.2)],
                                         startPoint: .topLeading, endPoint: .bottomTrailing))
                    .overlay(Text("n.").font(.system(size: 92, weight: .bold)))
                    .gesture(pull)
            }
            if let current = player.current { LabelPair(track: current).simultaneousGesture(pull) }
            if !player.notice.isEmpty {
                Button { player.notice = "" } label: { Text(verbatim: player.notice).font(.footnote) }
            }
            VStack {
                Slider(value: Binding(get: { min(target ?? player.position, max(1, player.duration)) },
                                      set: { target = $0 }),
                       in: 0...max(1, player.duration), onEditingChanged: { editing in
                    if editing { expected = player.generation }
                    else if let value = target {
                        player.seek(value, generation: expected)
                        target = nil
                    }
                }).disabled(player.duration <= 0)
                HStack {
                    Text(time(target ?? player.position))
                    Spacer()
                    Text(time(player.duration))
                }.monospacedDigit().foregroundColor(.secondary)
            }
            HStack(spacing: 36) {
                Button { player.play("previous") } label: { Image(systemName: "backward.end.fill").frame(width: 48, height: 48) }
                Button { player.play("toggle") } label: {
                    Image(systemName: player.paused ? "play.circle.fill" : "pause.circle.fill").font(.system(size: 68))
                }
                Button { player.play("next") } label: { Image(systemName: "forward.end.fill").frame(width: 48, height: 48) }
            }.font(.title)
            HStack {
                Image(systemName: "speaker.fill")
                Slider(value: Binding(get: { volume ?? player.volume }, set: { volume = $0 }),
                       in: 0...100, onEditingChanged: { editing in
                    if !editing, let value = volume {
                        player.send("volume", ["value":value])
                        volume = nil
                    }
                }).accessibilityLabel("Громкость плеера")
                Image(systemName: "speaker.wave.3.fill")
            }
            HStack {
                Menu("Повтор") {
                    Button("Выключить") { player.send("repeat-mode", ["mode":"off"]) }
                    Button("Один трек") { player.send("repeat-mode", ["mode":"one"]) }
                    Button("Всю очередь") { player.send("repeat-mode", ["mode":"all"]) }
                }
                Spacer()
                Button(showingLyrics ? "Обложка" : "Текст") {
                    showingQueue = false
                    showingLyrics.toggle()
                }
                Spacer()
                if let url = player.current?.shareURL {
                    ShareLink(item: url) { Image(systemName: "square.and.arrow.up") }
                    Spacer()
                }
                Menu("Таймер") {
                    Button("До конца трека") { player.send("sleep", ["mode":"track"]) }
                    Button("30 минут") { player.send("sleep", ["mode":"minutes","minutes":30]) }
                    Button("Выключить") { player.send("sleep", ["mode":"off"]) }
                }
            }.frame(height: 44)
        }.padding().preferredColorScheme(.dark)
    }
}
