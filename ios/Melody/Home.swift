import SwiftUI

#if os(iOS)
struct Home: View {
    @Environment(Store.self) private var store
    let board: Snapshot
    var space: Workspace { board.space }
    var title: String {
        switch store.page {
        case .inbox: "会话"
        case .pending: "待办"
        case .bots: "Bot"
        case .settings: "管理"
        }
    }

    var body: some View {
        @Bindable var state = store
        TabView(selection: $state.page) {
            Inbox(space: space)
                .tabItem { Label("会话", systemImage: "bubble.left.and.bubble.right") }.tag(Page.inbox)
            PendingList(board: board)
                .tabItem { Label("待办", systemImage: "checklist") }.tag(Page.pending)
                .badge(space.pending.count + store.here.count + clientRequests.count + nodesToConfirm.count)
            Bots(space: space, owner: board.me.owner)
                .tabItem { Label("Bot", systemImage: "waveform") }.tag(Page.bots)
            Settings(board: board)
                .tabItem { Label("管理", systemImage: "slider.horizontal.3") }.tag(Page.settings)
                .badge(nodesToConfirm.count + clientRequests.count)
        }
        .id(space.id)
        .navigationTitle(title)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Menu {
                    ForEach(board.spaces) { item in
                        Button { store.choose(item.id) } label: {
                            if item.id == space.id { Label(item.name, systemImage: "checkmark") }
                            else { Text(item.name) }
                        }
                    }
                    if board.me.owner {
                        Divider()
                        Button("新建空间", systemImage: "plus") { store.editor = .space(true) }
                    }
                } label: {
                    HStack(spacing: 7) {
                        Mark(size: 25)
                        Text(space.name).lineLimit(1).font(.subheadline.weight(.semibold))
                        Image(systemName: "chevron.down").font(.caption2.bold())
                    }
                }
                .disabled(store.busy).accessibilityIdentifier("spaces")
            }
            ToolbarItem(placement: .topBarTrailing) {
                if store.page == .inbox || store.page == .bots {
                    Menu {
                        Button("新建会话", systemImage: "square.and.pencil") { store.editor = .create("") }
                        if board.me.owner {
                            Button("新建 Bot", systemImage: "waveform") { store.editor = .bot(nil) }
                            Button("查阅桌面历史", systemImage: "clock.arrow.circlepath") { store.editor = .history }
                            Button("接入 Node", systemImage: "desktopcomputer") { store.editor = .invite(true) }
                        }
                    } label: {
                        Image(systemName: "plus").accessibilityLabel("新建")
                    }.accessibilityIdentifier("new")
                }
            }
        }
    }

    private var clientRequests: [Account] { board.me.owner ? board.clients.filter { $0.pending == true } : [] }
    private var nodesToConfirm: [Machine] {
        board.me.owner ? space.machines.filter { !$0.approved && !$0.revoked } : []
    }
}

#endif

struct Inbox: View {
    @Environment(Store.self) private var store
    let space: Workspace
    @State private var query = ""
    @State private var filter = Filter.open
    enum Filter: String, CaseIterable {
        case open = "全部", unread = "未读", active = "进行中", closed = "已结束"
    }

    private var sessions: [Session] {
        space.ordered.filter { session in
            if filter == .closed ? !session.closed : session.closed { return false }
            if filter == .active && !session.phase.active { return false }
            if filter == .unread && session.unread != true { return false }
            return query.trimmed.isEmpty || [session.name, session.preview ?? "", space.project(session), session.project]
                .contains { $0.localizedCaseInsensitiveContains(query.trimmed) }
        }
    }

    var body: some View {
        List {
            if !store.here.isEmpty {
                Button("有 \(store.here.count) 项请求待核对", systemImage: "arrow.clockwise.circle") {
                    store.editor = .receipts
                }.foregroundStyle(Color.amber)
            }
            if !space.sessions.isEmpty {
                Picker("筛选会话", selection: $filter) {
                    ForEach(Filter.allCases, id: \.self) { entry in Text(entry.rawValue).tag(entry) }
                }.pickerStyle(.segmented)
                    .listRowSeparator(.hidden)
                    .listRowInsets(.init(top: 4, leading: 18, bottom: 12, trailing: 18))
            }
            if let main = space.bot(space.mainBot), main.recovered != true, query.isEmpty, filter == .open {
                let conversation = space.sessions.first { $0.id == main.mainSession && !$0.closed }
                Button {
                    if let conversation { store.open(conversation.id) }
                    else { store.editor = .create(main.id) }
                } label: {
                    HStack(spacing: 13) {
                        Mark(size: 42)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(main.name).font(.headline).foregroundStyle(.primary)
                            Text("主 Bot · " + (conversation?.name ?? "开始对话")).font(.subheadline)
                                .foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer(minLength: 8)
                        Image(systemName: "arrow.up.right").foregroundStyle(Color.melody)
                    }
                    .padding(14)
                    .background(Color.melody.opacity(0.085), in: RoundedRectangle(cornerRadius: 18))
                }
                .buttonStyle(.plain).listRowSeparator(.hidden)
                .listRowInsets(.init(top: 2, leading: 18, bottom: 8, trailing: 18))
            }
            ForEach(sessions) { session in
                SessionRow(space: space, session: session)
            }
            if sessions.isEmpty {
                ContentUnavailableView {
                    Label(space.sessions.isEmpty ? "开始一段会话" : "没有匹配的会话", systemImage: "bubble.left.and.bubble.right")
                } description: {
                    if space.nodes.isEmpty {
                        Text("先在管理中确认执行设备，再选择项目。")
                    } else if space.sessions.isEmpty {
                        Text("选择一个项目，直接使用 Codex 或交给 Bot。")
                    }
                } actions: {
                    if space.sessions.isEmpty {
                        Button(space.nodes.isEmpty ? "查看设备" : "新建会话") {
                            if space.nodes.isEmpty { store.page = .settings }
                            else { store.editor = .create("") }
                        }.buttonStyle(.borderedProminent)
                    }
                }.listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .refreshable { await store.refresh() }
        #if os(iOS)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "搜索项目和会话")
        #else
        .searchable(text: $query, placement: .sidebar, prompt: "搜索项目和会话")
        #endif
    }
}

struct SessionRow: View {
    @Environment(Store.self) private var store
    let space: Workspace
    let session: Session
    var body: some View {
        Button { store.open(session.id) } label: {
            HStack(alignment: .top, spacing: 13) {
                ProjectAvatar(name: space.project(session), independent: session.bot.isEmpty)
                    .overlay(alignment: .topTrailing) {
                        if session.unread == true {
                            Circle().fill(Color.melody).frame(width: 10, height: 10)
                                .overlay(Circle().stroke(Color.unreadBorder, lineWidth: 2))
                        }
                    }
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(session.name).font(.headline).lineLimit(1)
                        Spacer(minLength: 5)
                        Text(session.updated.date, format: Calendar.current.isDateInToday(session.updated.date) ?
                            .dateTime.hour().minute() : .dateTime.month().day())
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Text(preview).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                        .multilineTextAlignment(.leading)
                    HStack(spacing: 8) {
                        PhaseText(phase: session.phase, title: session.status)
                        Text(space.project(session)).foregroundStyle(.secondary).lineLimit(1)
                        if session.parent != nil { Image(systemName: "arrow.turn.down.right").foregroundStyle(.secondary) }
                    }.font(.caption)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 8).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .listRowBackground(store.path.last == session.id ? Color.melody.opacity(0.13) : Color.clear)
        #endif
        .accessibilityIdentifier("session-row")
        .accessibilityValue(session.unread == true ? "未读" : "已读")
    }

    private var preview: String {
        if let ask = session.ask { return ask.title }
        if let last = session.preview, !last.isEmpty { return last }
        return session.info.isEmpty ? "还没有消息" : session.info
    }
}

struct PhaseText: View {
    let phase: Phase
    var title: String? = nil
    private var color: Color {
        switch phase {
        case .input, .approval, .queued, .unknown: .amber
        case .running, .delivered: .blue
        case .blocked, .failed: .red
        case .completed: .melody
        default: .secondary
        }
    }
    var body: some View {
        HStack(spacing: 5) {
            Circle().frame(width: 6, height: 6)
            Text(title ?? phase.title).fontWeight(.medium)
        }.foregroundStyle(color)
    }
}

struct ProjectAvatar: View {
    let name: String
    var independent = false
    private var color: Color {
        let palette: [Color] = [.melody, .indigo, .teal, .purple, .brown, .blue]
        return independent ? .secondary : palette[name.utf8.reduce(0) { $0 + Int($1) } % palette.count]
    }
    var body: some View {
        Group {
            if independent { Image(systemName: "terminal") }
            else { Text(String(name.prefix(1))).fontDesign(.rounded) }
        }
        .font(.title3.weight(.semibold)).foregroundStyle(color)
        .frame(width: 46, height: 46)
        .background(color.opacity(0.11), in: RoundedRectangle(cornerRadius: 15))
        .accessibilityHidden(true)
    }
}

struct PendingList: View {
    @Environment(Store.self) private var store
    let board: Snapshot
    var space: Workspace { board.space }
    var body: some View {
        List {
            if !store.here.isEmpty {
                Button("核对 \(store.here.count) 项操作回执", systemImage: "clock.arrow.circlepath") { store.editor = .receipts }
            }
            if !space.pending.isEmpty {
                Section("需要处理") {
                    ForEach(space.pending) { SessionRow(space: space, session: $0) }
                }
            }
            if board.me.owner {
                ForEach(space.machines.filter { !$0.approved && !$0.revoked }) { node in
                    Button("核对设备 · " + node.name, systemImage: "desktopcomputer") { store.editor = .device(node) }
                }
                ForEach(board.clients.filter { $0.pending == true }) { account in
                    Button("核对设备 · " + account.name, systemImage: "laptopcomputer.and.iphone") { store.page = .settings }
                }
            }
            let running = space.ordered.filter { $0.phase.active && $0.ask == nil && $0.phase != .unknown }
            if !running.isEmpty {
                Section("进行中") {
                    ForEach(running) { SessionRow(space: space, session: $0) }
                }
            }
        }
        .overlay {
            if !space.sessions.contains(where: { $0.phase.active }) && store.here.isEmpty &&
                !space.machines.contains(where: { !$0.revoked && !$0.approved }) &&
                !board.clients.contains(where: { $0.pending == true }) {
                ContentUnavailableView("暂时没有待办", systemImage: "checkmark.circle",
                                       description: Text("需要你处理的请求会显示在这里。"))
            }
        }
        .refreshable { await store.refresh() }
    }
}

struct Bots: View {
    @Environment(Store.self) private var store
    let space: Workspace
    let owner: Bool

    var body: some View {
        List {
            ForEach(space.bots) { bot in
                Section {
                    HStack(spacing: 12) {
                        ProjectAvatar(name: bot.name)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(bot.name).font(.headline)
                            Text(bot.project + " · " + (space.machine(bot.host)?.name ?? "未连接"))
                                .foregroundStyle(.secondary).font(.subheadline)
                        }
                        Spacer()
                        if owner {
                            Button("配置", systemImage: "slider.horizontal.3") { store.editor = .bot(bot) }
                                .labelStyle(.iconOnly).buttonStyle(.borderless)
                        }
                    }
                    if bot.recovered != true {
                        if let id = bot.mainSession, let main = space.session(id), !main.closed {
                            Button(main.name, systemImage: "bubble.left") { store.open(id) }
                        }
                        Button("新建会话", systemImage: "plus") { store.editor = .create(bot.id) }
                        if owner {
                            let primary = space.mainBot == bot.id
                            Button(primary ? "取消主 Bot" : "设为主 Bot", systemImage: primary ? "star.slash" : "star") {
                                Task { await store.perform(["type": "primary", "bot": primary ? "" : bot.id]) }
                            }.disabled(!store.canAct)
                        }
                    }
                } header: {
                    if space.mainBot == bot.id { Text("主 Bot") }
                    else if bot.recovered == true { Text("恢复记录") }
                }
            }
        }
        .overlay {
            if space.bots.isEmpty {
                ContentUnavailableView {
                    Label("还没有 Bot", systemImage: "waveform")
                } description: {
                    Text("为不同项目保留背景和决定，用主 Bot 统一调度。")
                } actions: {
                    if owner {
                        Button("新建 Bot") { store.editor = .bot(nil) }.buttonStyle(.borderedProminent)
                    }
                }
            }
        }
        .refreshable { await store.refresh() }
    }
}
