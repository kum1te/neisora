import SwiftUI

struct QueueView: View {
    @ObservedObject var player: Player
    let close: () -> Void

    var body: some View {
        let token = player.queueID
        let rows = player.queue
        List {
            ForEach(rows.indices, id: \.self) { i in
                Button {
                    if player.queueID == token { player.select(i); close() }
                } label: {
                    HStack {
                        if i == player.selected { Image(systemName: "waveform") }
                        VStack(alignment: .leading) {
                            Text(verbatim: rows[i].title).font(.headline)
                            Text(verbatim: rows[i].artist).foregroundColor(.secondary)
                        }.lineLimit(1)
                    }
                }
                .contextMenu {
                    if i > player.selected + 1 {
                        Button("Слушать следующим") {
                            player.send("move-queued", ["generation":token,"from":i,"to":player.selected+1])
                        }
                    }
                    if i > player.selected {
                        Button("Убрать из очереди", role: .destructive) {
                            player.send("remove-queued", ["generation":token,"positions":[i]])
                        }
                    }
                }
            }
            if player.queueMore {
                Button("Загрузить ещё") { player.send("more-queue", ["generation":token]) }
            }
        }.listStyle(.plain)
        HStack {
            if !player.dynamic && rows.count > 1 {
                Button(player.shuffled ? "Вернуть порядок" : "Перемешать") {
                    if token == player.queueID { player.send("shuffle") }
                }
            }
            if player.canUndo {
                Spacer()
                Button("Отменить") {
                    if token == player.queueID { player.send("undo-queue") }
                }
            }
        }
    }
}

struct LyricsView: View {
    @ObservedObject var player: Player
    @State private var follow = true

    var body: some View {
        let lines = player.timedLines
        let selected = player.activeLine
        let generation = player.generation
        VStack {
            ScrollViewReader { reader in
                ScrollView {
                    if lines.isEmpty {
                        Text(verbatim: player.plain.isEmpty
                             ? (player.lyricStatus.isEmpty ? "Загрузка текста…" : player.lyricStatus)
                             : player.plain)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        LazyVStack(alignment: .leading, spacing: 16) {
                            ForEach(lines.indices, id: \.self) { index in
                                Button {
                                    follow = true
                                    player.seek(lines[index].time + player.lyricOffset, generation: generation)
                                } label: {
                                    Text(verbatim: lines[index].text).font(.title3.bold())
                                        .foregroundColor(index == selected ? .white : .secondary)
                                        .multilineTextAlignment(.leading)
                                }.id(index)
                            }
                        }
                    }
                }
                .simultaneousGesture(DragGesture().onChanged { _ in follow = false })
                .onChange(of: selected) { line in
                    if follow && line >= 0 { reader.scrollTo(line, anchor: .center) }
                }
            }
            HStack {
                if !lines.isEmpty {
                    Button("−0,5") { player.send("lyric-offset", ["delta":-0.5]) }
                    Spacer()
                    Button(String(format: "%.1f с", player.lyricOffset)) { player.send("lyric-offset") }
                    Spacer()
                    Button("+0,5") { player.send("lyric-offset", ["delta":0.5]) }
                    Spacer()
                }
                Button { player.send("lyrics", ["refresh":true]) } label: {
                    Image(systemName: "arrow.clockwise").frame(width: 44, height: 44)
                }
            }
        }
        .task(id: generation) {
            follow = true
            if generation == player.generation { player.send("lyrics") }
        }
    }
}
