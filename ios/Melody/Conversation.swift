import SwiftUI

struct SessionScreen: View {
    @Environment(Store.self) private var store
    let id: String
    var body: some View {
        if let board = store.board, let session = board.focus, session.id == id {
            Conversation(board: board, session: session)
                .id(session.id)
        } else if store.connection.isEmpty {
            ProgressView("正在打开会话…")
        } else {
            ConnectionProblem()
        }
    }
}

struct Conversation: View {
    @Environment(Store.self) private var store
    let board: Snapshot
    let session: Session
    @State private var stopTarget: String?
    @State private var tailVisible = true
    @State private var limit = 80
    var space: Workspace { board.space }
    var work: Work? { space.task(session.current) }
    var messages: [Message] { session.messages ?? [] }
    var canStop: Bool {
        guard let work, work.children.isEmpty && work.plan == nil else { return false }
        return session.phase.active && session.phase != .unknown
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                PhaseText(phase: session.phase, title: session.status)
                Text([space.project(session), space.machine(session.node)?.name]
                    .compactMap { $0 }.joined(separator: " · "))
                    .lineLimit(1).foregroundStyle(.secondary)
                Spacer()
                if canStop {
                    Button("中止", systemImage: "stop.circle") { stopTarget = work?.id }
                        .tint(.red).foregroundStyle(.red).disabled(!store.canAct)
                }
            }.font(.subheadline).padding(.horizontal, 18).padding(.vertical, 12)
            Divider()
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 18) {
                        if let parent = space.task(session.parent) {
                            Button("返回委派来源", systemImage: "arrow.up.left") { store.open(parent.session) }
                        }
                        if messages.count > limit {
                            Button("查看更早的消息") { limit += 80 }
                        }
                        if messages.isEmpty && !session.phase.active {
                            ContentUnavailableView("从这里开始", systemImage: "text.bubble", description: Text("把任务或问题发给 \(space.project(session))。"))
                        }
                        ForEach(messages.suffix(limit)) { message in
                            Bubble(message: message, sender: space.bot(session.bot)?.name ?? "Codex")
                        }
                        if let desktop = session.desktop, board.me.owner {
                            DesktopList(session: session, entries: desktop)
                        }
                        if !session.info.isEmpty, session.info != session.ask?.title, session.info != messages.last?.text,
                           session.phase.active || session.phase == .failed || session.phase == .blocked {
                            Text(session.info).font(.footnote).foregroundStyle(.secondary)
                                .accessibilityIdentifier("work-info")
                        }
                        if let job = work, let ask = session.ask {
                            DecisionCard(item: ask, job: job, space: space)
                                .id(ask.id)
                        }
                        if let job = work, session.phase == .unknown && job.children.isEmpty && job.delivery == "received" {
                            Button("核对原任务记录", systemImage: "arrow.clockwise") {
                                Task { await store.perform(["type":"recover", "run":job.id]) }
                            }.disabled(!store.canAct)
                        }
                        ForEach(space.work.filter { $0.session == session.id && (!$0.children.isEmpty || $0.result != nil) }) { run in
                            WorkDetails(run: run, session: session, space: space)
                        }
                        Color.clear.frame(height: 1)
                            .id("latest")
                            .onAppear { tailVisible = true }
                            .onDisappear { tailVisible = false }
                            .task(id: messages.last?.id) { await store.seen(session) }
                    }.padding(18)
                }
                .defaultScrollAnchor(.bottom)
                #if os(iOS)
                .scrollDismissesKeyboard(.interactively)
                #endif
                .onChange(of: messages.last?.id) { _, _ in
                    if tailVisible || messages.last?.role == "user" { reader.scrollTo("latest", anchor: .bottom) }
                }
                .onChange(of: session.ask?.id) { _, value in
                    if value != nil && tailVisible { reader.scrollTo("latest", anchor: .bottom) }
                }
                .overlay(alignment: .bottomTrailing) {
                    if !tailVisible {
                        Button { withAnimation { reader.scrollTo("latest", anchor: .bottom) } } label: {
                            Image(systemName: "arrow.down").padding(12).background(.regularMaterial, in: Circle())
                        }.padding().accessibilityLabel("回到最新消息")
                    }
                }
            }
            if session.recovered == true || session.imported != nil {
                HStack {
                    Text("只读历史").font(.footnote).foregroundStyle(.secondary)
                    if session.imported == "refreshable" && board.me.owner {
                        Button("同步最新记录") {
                            Task { await store.perform(["type":"history", "session":session.id, "external":""]) }
                        }.disabled(!store.canAct || session.phase.active)
                    }
                }.padding()
            } else if session.closed {
                Button("重新打开会话") {
                    Task { await store.perform(["type":"close", "session":session.id, "closed":false]) }
                }.padding().disabled(!store.canAct)
            } else if session.desktop == nil {
                Composer(space: space, session: session, job: work)
            }
        }
        .background(Color.canvas)
        .navigationTitle(session.name)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("会话设置", systemImage: "ellipsis.circle") { store.editor = .session(session) }
                    .accessibilityIdentifier("session-settings")
            }
        }
        .confirmationDialog("中止当前任务？", isPresented: Binding(
            get: { stopTarget != nil },
            set: { if !$0 { stopTarget = nil } }
        ), titleVisibility: .visible, presenting: stopTarget) { id in
            Button("中止任务", role: .destructive) {
                guard store.board?.focus?.current == id, canStop else {
                    store.error = "当前任务已变化，请重新核对。"
                    return
                }
                Task { await store.perform(["type":"stop", "run":id]) }
            }
        } message: { _ in Text("已执行的部分会保留。请以执行设备的最终回执为准。") }
    }
}

struct Bubble: View {
    let message: Message
    let sender: String
    private var mine: Bool { message.role == "user" }

    @ViewBuilder
    private var decision: some View {
        if let operation = message.approval, let text = operation.command ?? operation.changes {
            VStack(alignment: .leading, spacing: 8) {
                Text(verbatim: text).font(.footnote.monospaced())
                    .textSelection(.enabled)
                    .accessibilityIdentifier("decision-content")
                if let folder = operation.folder { WorkingDirectory(path: folder) }
            }
            .padding(.horizontal, 14).padding(.vertical, 11)
            .background(Color.paper, in: RoundedRectangle(cornerRadius: 14))
        }
    }

    var body: some View {
        if message.role == "system" {
            VStack(alignment: .leading, spacing: 5) {
                Text(message.text).font(.footnote).foregroundStyle(.secondary)
                decision
            }.textSelection(.enabled)
        } else {
            HStack(spacing: 0) {
                if mine { Spacer(minLength: 35) }
                VStack(alignment: mine ? .trailing : .leading, spacing: 6) {
                    HStack(spacing: 6) {
                        if !mine { Text(sender).fontWeight(.semibold) }
                        Text(message.time.date, style: .time)
                    }.font(.caption).foregroundStyle(.secondary)
                    Text(verbatim: message.text)
                        .textSelection(.enabled)
                        .lineSpacing(3)
                        .padding(.horizontal, 15).padding(.vertical, 11)
                        .foregroundStyle(mine ? Color.melodyInk : .primary)
                        .background(mine ? Color.melodyFill : .paper, in: RoundedRectangle(cornerRadius: 17))
                    decision
                }
                if !mine { Spacer(minLength: 20) }
            }
        }
    }
}

struct Composer: View {
    @Environment(Store.self) private var store
    let space: Workspace
    let session: Session
    let job: Work?
    @State private var draft = ""
    @State private var mode: Bool?
    @State private var node = ""
    @State private var features = ""
    @State private var showOptions = false
    @FocusState private var focused: Bool
    private var canPlan: Bool { !session.bot.isEmpty && session.parent == nil }
    private var plan: Bool { canPlan && (mode ?? (space.mainBot == session.bot)) }
    private var steer: Bool {
        guard let job else { return false }
        return session.phase == .running && session.ask == nil && job.children.isEmpty &&
            job.mode != "history" && job.mode != "check"
    }
    private var allowed: Bool { !session.phase.active || steer }
    private var canSend: Bool {
        store.canAct && allowed && !draft.trimmed.isEmpty && draft.utf16.count <= 16000
    }
    private var prompt: String {
        if !allowed { return "等待当前操作完成" }
        if steer { return "补充当前任务的要求" }
        return plan ? "描述要安排的工作" : "发送消息"
    }

    var body: some View {
        if session.ask == nil { fields }
    }

    private var fields: some View {
        VStack(spacing: 8) {
            if showOptions && !session.phase.active {
                if canPlan {
                    Picker("执行方式", selection: Binding(get: { plan }, set: { mode = $0 })) {
                        Text("直接对话").tag(false)
                        Text("规划与委派").tag(true)
                    }.pickerStyle(.segmented)
                    if plan {
                        Picker("指定执行设备", selection: $node) {
                            Text("自动选择设备").tag("")
                            ForEach(space.nodes.filter { space.bot(session.bot)?.nodes.contains($0.id) == true }) { item in Text(item.name).tag(item.id) }
                        }
                    }
                }
                TextField("所需能力，用逗号分隔", text: $features).font(.subheadline)
                if session.parent == nil {
                    Button("跨设备验证版本", systemImage: "desktopcomputer") { store.editor = .check(session) }
                        .font(.subheadline)
                }
            }
            if plan && !session.phase.active && !showOptions {
                Text("规划与委派 · 计划确认后执行").font(.caption).foregroundStyle(.secondary)
            }
            HStack(alignment: .bottom, spacing: 10) {
                if !session.phase.active {
                    Button { showOptions.toggle() } label: {
                        Image(systemName: showOptions ? "xmark.circle" : "plus.circle").font(.title2)
                            .frame(width: 34, height: 42)
                    }.accessibilityLabel("调度选项")
                }
                TextField(prompt, text: $draft, axis: .vertical)
                    .lineLimit(1...6).focused($focused).padding(.horizontal, 14).padding(.vertical, 10)
                    .background(Color.canvas, in: RoundedRectangle(cornerRadius: 19))
                    #if os(macOS)
                    .textFieldStyle(.plain)
                    #endif
                    .accessibilityIdentifier("composer")
                    .disabled(!allowed || store.busy)
                Button {
                    let text = draft.trimmed
                    var command: Fields = ["type":"send", "session":session.id, "text":text, "mode":plan ? "plan" : "chat",
                                          "node":plan ? node : session.node, "requires":features.items]
                    if steer, let job { command = ["type":"steer", "text":text, "run":job.id] }
                    Task {
                        if await store.perform(command) != nil {
                            draft = ""
                            showOptions = false
                            focused = false
                        }
                    }
                } label: {
                    Image(systemName: "arrow.up.circle.fill").font(.system(size: 35)).frame(width: 42, height: 42)
                        .foregroundStyle(canSend ? Color.melodyFill : Color.secondary.opacity(0.55))
                }
                #if os(macOS)
                .keyboardShortcut(.return, modifiers: .command)
                .help(steer ? "追加要求 (⌘↩)" : "发送 (⌘↩)")
                #endif
                .accessibilityLabel(steer ? "追加要求" : "发送")
                .accessibilityIdentifier("send")
                .disabled(!canSend)
            }
        }
        #if os(macOS)
        .buttonStyle(.plain)
        #endif
        .padding(.horizontal, 12).padding(.vertical, 10).background(Color.paper)
    }
}

struct DesktopList: View {
    @Environment(Store.self) private var store
    let session: Session
    let entries: [DesktopItem]
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("桌面会话 · 只读").font(.headline)
            Text("选择后将同步该会话历史到当前空间，获准的成员可查阅。").font(.footnote).foregroundStyle(.secondary)
            ForEach(entries) { entry in
                Button {
                    if let linked = entry.session { store.open(linked) }
                    else { Task { await store.perform(["type":"history","session":session.id,"external":entry.id]) } }
                } label: {
                    Label(entry.title, systemImage: entry.session == nil ? "arrow.down.circle" : "bubble.left")
                }.disabled(!store.canAct || session.phase.active)
            }
            Button("刷新列表", systemImage: "arrow.clockwise") {
                Task { await store.perform(["type":"history","session":session.id,"external":""]) }
            }.disabled(!store.canAct || session.phase.active)
        }.padding().background(Color.paper, in: RoundedRectangle(cornerRadius: 16))
    }
}
